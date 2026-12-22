//! `MSTREAM_WINDOW_STATS=<path>`: a spike lever, hidden like the others,
//! that writes what the window's frames cost as JSON when the window
//! closes. It is how the spike weighs the window against the terminal
//! without a profiler: how long the window took to put its first frame on
//! the GPU and what each stage of the startup before it cost (the faces
//! found, the GPU's adapter and device, the pipelines, the first draw), how
//! many frames it drew and how many of those presented nothing,
//! and the spread of three timings — the backend's flush (where
//! ratatui-wgpu shapes the dirty rows, encodes and presents), the loop's
//! whole `frame` half (the tick, the render into the buffer and that
//! flush), and the whole redraw the window handles (the frame plus the
//! script's step and any dump).
//!
//! A frame presents when it changed a cell, when its egui pass changed what
//! a layer paints, or when it made a present that was owed. The cells are
//! counted in [`Counted`], a pass-through backend the window always draws
//! through: ratatui hands a backend only the cells that differ from the
//! last frame, so the cells it is handed say whether a frame changed any,
//! which nothing else outside ratatui-wgpu can. It costs a counter per
//! changed cell. egui hands the backend no cell: the panel's and the
//! chrome's passes leave their cells blank and are painted over them by
//! the post-processor, which presents for a pass that changed what its
//! layer paints though no cell changed (covers.rs, `needs_update`; a pass
//! that paints what the last one painted presents nothing, panel.rs,
//! `Paint::land`). So the window also tells the lever whether the frame
//! painted egui anew (`Board::panel_painted`, the same test that shows a
//! window made hidden), save a frame that retried a present the surface
//! had refused and was refused again: it painted egui, and presented
//! nothing ([`painted_presented`]). Before egui was counted (December
//! 2026) the fields that hang on a present (`first_present_ms`,
//! `first_visible_present_ms`, `frames_unchanged`, `present_flush_ms`)
//! meant "changed a cell": a screen drawn by egui alone read as unchanged
//! frames, and its first present waited for the first frame that changed
//! a cell, however late that came; reports from before then are read that
//! way. Until a pass the same as the last was no news (later that month,
//! after PR 108's tour), every frame that ran an egui pass presented and
//! counted as a present. A frame that presents only for a cover (one
//! landing or moving on a still screen with no egui on it) still counts as
//! unchanged; the covers' own `processed` counts every present.
//!
//! The timings cost clock reads, and asking the board costs its locks, so
//! without the lever there are none: no flush is timed, no redraw is
//! clocked and the board is not asked (`Counted::new` is told, and the
//! window holds no [`Stats`]).

use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};

/// A backend that says how many cells each draw handed it and, when it is
/// timing, how long its last flush took; everything else goes straight
/// through. Deref reaches the wrapped backend's own methods (`get_text`,
/// `resize`). Named by the crate, though its module is the window's,
/// because a face's frame half takes the window's terminal
/// (`WindowTerminal`) and so names it.
pub(crate) struct Counted<B> {
    inner: B,
    /// Cells handed to `draw` since [`Counted::take_cells`] last asked.
    cells: u64,
    /// Whether flushes are timed: only while the stats lever is set.
    timed: bool,
    /// The last flush's time; zero when not timing.
    flushed: Duration,
    /// A flush came since [`Counted::take_drew`] last asked: the face drew
    /// (every ratatui draw ends in one), though perhaps no cell changed.
    drew: bool,
}

impl<B> Counted<B> {
    pub(super) fn new(inner: B, timed: bool) -> Self {
        Self { inner, cells: 0, timed, flushed: Duration::ZERO, drew: false }
    }

    /// The cells drawn since the last call, and the last flush's time
    /// (zero when not timing).
    pub(super) fn take_cells(&mut self) -> (u64, Duration) {
        (std::mem::take(&mut self.cells), self.flushed)
    }

    /// Whether the face drew since the last call: a pass with nothing new
    /// skips its draw (`gui::Ctx::gate`).
    pub(super) fn take_drew(&mut self) -> bool {
        std::mem::take(&mut self.drew)
    }
}

impl<B> Deref for Counted<B> {
    type Target = B;
    fn deref(&self) -> &B {
        &self.inner
    }
}

impl<B> DerefMut for Counted<B> {
    fn deref_mut(&mut self) -> &mut B {
        &mut self.inner
    }
}

impl<B: Backend> Backend for Counted<B> {
    type Error = B::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        let cells = &mut self.cells;
        self.inner.draw(content.inspect(|_| *cells += 1))
    }

    fn append_lines(&mut self, n: u16) -> Result<(), Self::Error> {
        self.inner.append_lines(n)
    }

    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.hide_cursor()
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.show_cursor()
    }

    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        self.inner.set_cursor_position(position)
    }

    fn clear(&mut self) -> Result<(), Self::Error> {
        self.inner.clear()
    }

    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        self.inner.clear_region(clear_type)
    }

    fn size(&self) -> Result<Size, Self::Error> {
        self.inner.size()
    }

    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.inner.window_size()
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.drew = true;
        if !self.timed {
            return self.inner.flush();
        }
        let started = Instant::now();
        let flushed = self.inner.flush();
        self.flushed = started.elapsed();
        flushed
    }
}

/// The timings, kept while the lever is set, and where they go at exit.
pub(super) struct Stats {
    path: PathBuf,
    /// `window::run`'s entry: the clock every "since" here is read on.
    started: Instant,
    /// The first frame that presented (`first_present_ms`): it handed the
    /// backend a cell or painted egui, and so drew to the GPU and asked
    /// for a present.
    first_present: Option<Duration>,
    /// The first such frame after the window came into view
    /// (`first_visible_present_ms`): on macOS the very first present finds
    /// the window occluded and is dropped, so this is when the player could
    /// first be seen. On Windows the window is shown by its first present,
    /// and that present is this one.
    first_visible: Option<Duration>,
    /// The last frame that presented.
    last_present: Option<Duration>,
    /// The window has said it is in view, and no present since.
    visible_pending: bool,
    /// Every frame half the window ran, skipped draws among them.
    frames: u64,
    /// Frames that presented nothing (`frames_unchanged`): no cell
    /// changed, no egui painted but to retry a present the surface
    /// refused again ([`painted_presented`]), no owed present made. The
    /// skipped are among them.
    unchanged: u64,
    /// Frames whose face skipped the draw: nothing new, nothing owed.
    skipped: u64,
    /// Cells handed to the backend (`cells_drawn`); egui's paint is none.
    cells: u64,
    flush_ms: Vec<f64>,
    /// Flushes of frames that presented: the ones that encode and
    /// present, where the GPU's cost shows. A frame of egui alone is among
    /// them, though its flush shapes no row: its paint is encoded there
    /// too, by the post-processor.
    present_flush_ms: Vec<f64>,
    frame_ms: Vec<f64>,
    redraw_ms: Vec<f64>,
    /// The startup's stages in the order they ran, each with what it took:
    /// what a window blank for seconds on one machine spent them on.
    stages: Vec<(String, f64)>,
    /// Inputs that came before the first frame and were replayed after
    /// it, and how many were dropped for want of room (held.rs).
    held: (u64, u64),
}

impl Stats {
    /// The lever's stats when `MSTREAM_WINDOW_STATS` names a file, their
    /// clock started now (`window::run`'s entry); `None`, and no clock
    /// read, without it.
    pub(super) fn from_env() -> Option<Self> {
        Some(Self::new(PathBuf::from(std::env::var_os("MSTREAM_WINDOW_STATS")?)))
    }

    fn new(path: PathBuf) -> Self {
        Self {
            path,
            started: Instant::now(),
            first_present: None,
            first_visible: None,
            last_present: None,
            visible_pending: false,
            frames: 0,
            unchanged: 0,
            skipped: 0,
            cells: 0,
            flush_ms: Vec::new(),
            present_flush_ms: Vec::new(),
            frame_ms: Vec::new(),
            redraw_ms: Vec::new(),
            stages: Vec::new(),
            held: (0, 0),
        }
    }

    /// One stage of the startup and what it took.
    pub(super) fn stage(&mut self, name: &str, took: Duration) {
        self.stages.push((name.to_string(), ms(took)));
    }

    /// The window came into view: the next present is the first seen.
    pub(super) fn visible(&mut self) {
        if self.first_visible.is_none() {
            self.visible_pending = true;
        }
    }

    /// The window was shown by the frame just presented (a hidden window,
    /// on Windows): that present is the first seen, not the repaint the
    /// show asks for after it. With no present yet, the next one is.
    pub(super) fn seen_as_presented(&mut self) {
        if self.first_visible.is_some() {
            return;
        }
        match self.last_present {
            Some(at) => self.first_visible = Some(at),
            None => self.visible_pending = true,
        }
    }

    /// A frame whose face skipped its draw; it counts among the unchanged
    /// too ([`Stats::frame`] is told of it as well).
    pub(super) fn skipped(&mut self) {
        self.skipped += 1;
    }

    /// One frame: the cells it drew, whether its egui paint presented (the
    /// panel or the chrome, which present though they hand the backend no
    /// cell; [`painted_presented`] says, not the board alone), whether its
    /// flush made a present that was owed (one that changed nothing, but
    /// put the screen up again), its flush, the frame half's time. Any of
    /// the three is a present.
    pub(super) fn frame(&mut self, cells: u64, painted: bool, repaid: bool, flush: Duration, frame: Duration) {
        self.frames += 1;
        self.cells += cells;
        self.flush_ms.push(ms(flush));
        self.frame_ms.push(ms(frame));
        if cells == 0 && !painted && !repaid {
            self.unchanged += 1;
            return;
        }
        self.present_flush_ms.push(ms(flush));
        let since = self.started.elapsed();
        self.last_present = Some(since);
        if self.first_present.is_none() {
            self.first_present = Some(since);
            self.stage("first_draw", frame);
            let stages: Vec<String> =
                self.stages.iter().map(|(name, took)| format!("{name} {took:.1}")).collect();
            eprintln!(
                "gui --window: first present at {:.1} ms; stages (ms): {}",
                ms(since),
                stages.join(", ")
            );
        }
        if self.visible_pending {
            self.visible_pending = false;
            self.first_visible = Some(since);
        }
    }

    /// Inputs held before the first frame, replayed after it, and dropped.
    pub(super) fn held(&mut self, replayed: u64, dropped: u64) {
        self.held = (replayed, dropped);
    }

    /// The whole redraw the frame was part of.
    pub(super) fn redraw(&mut self, took: Duration) {
        self.redraw_ms.push(ms(took));
    }

    /// The report, to the lever's file; said on stderr either way.
    /// `covers` is the cover post-processor's own count: how many frames
    /// it composited, which with covers on screen is not only the frames
    /// that changed a cell.
    pub(super) fn write(&self, covers: Option<serde_json::Value>) {
        let wall = self.started.elapsed();
        let report = serde_json::json!({
            "wall_ms": ms(wall),
            "first_present_ms": self.first_present.map(ms),
            "first_visible_present_ms": self.first_visible.map(ms),
            "startup_ms": self
                .stages
                .iter()
                .map(|(name, took)| serde_json::json!({ "stage": name, "ms": took }))
                .collect::<Vec<_>>(),
            "frames": self.frames,
            "frames_unchanged": self.unchanged,
            "frames_skipped": self.skipped,
            "frames_per_s": self.frames as f64 / wall.as_secs_f64().max(f64::EPSILON),
            "cells_drawn": self.cells,
            "frame_ms": spread(&self.frame_ms),
            "flush_ms": spread(&self.flush_ms),
            "present_flush_ms": spread(&self.present_flush_ms),
            "redraw_ms": spread(&self.redraw_ms),
            "held_input": { "replayed": self.held.0, "dropped": self.held.1 },
            "covers": covers,
        });
        let text = serde_json::to_string_pretty(&report).unwrap_or_default() + "\n";
        match std::fs::write(&self.path, text) {
            Ok(()) => eprintln!("gui --window: stats to {}", self.path.display()),
            Err(e) => eprintln!("gui --window: stats to {}: {e}", self.path.display()),
        }
    }
}

/// A stopwatch for the startup's stages, running only with the lever: each
/// mark records the time since the last one (or since it started) as a
/// stage, so the stages add up to the time they cover.
pub(super) struct Lap(Option<Instant>);

impl Lap {
    pub(super) fn start(stats: &Option<Stats>) -> Self {
        Lap(stats.is_some().then(Instant::now))
    }

    pub(super) fn mark(&mut self, stats: &mut Option<Stats>, name: &str) {
        if let (Some(at), Some(stats)) = (self.0.as_mut(), stats.as_mut()) {
            let now = Instant::now();
            stats.stage(name, now - *at);
            *at = now;
        }
    }
}

/// Whether a frame's egui paint presented, as the lever counts it. A
/// present the surface refuses (a window occluded on macOS, a surface
/// lost) stays owed, and every frame drawn to retry it paints egui whole
/// again: one that came in owing and still owes presented nothing. The
/// frame that first asked for it did ask, as a frame of cells does, and
/// the retry that goes through is the owed present made.
pub(super) fn painted_presented(painted: bool, owed: bool, still_owed: bool) -> bool {
    painted && !(owed && still_owed)
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// p50, p95, max and mean of a set of timings, nearest-rank; nulls for
/// none.
fn spread(times: &[f64]) -> serde_json::Value {
    if times.is_empty() {
        return serde_json::json!({ "n": 0, "p50": null, "p95": null, "max": null, "mean": null });
    }
    let mut sorted = times.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let rank = |p: f64| sorted[((p * n as f64).ceil() as usize).clamp(1, n) - 1];
    serde_json::json!({
        "n": n,
        "p50": rank(0.50),
        "p95": rank(0.95),
        "max": sorted[n - 1],
        "mean": sorted.iter().sum::<f64>() / n as f64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_is_nearest_rank() {
        let times: Vec<f64> = (1..=100).map(f64::from).collect();
        let got = spread(&times);
        assert_eq!(got["p50"], 50.0);
        assert_eq!(got["p95"], 95.0);
        assert_eq!(got["max"], 100.0);
        assert_eq!(spread(&[7.0])["p95"], 7.0);
        assert_eq!(spread(&[])["n"], 0);
    }

    /// Only the cells ratatui hands over are counted, so a second draw of
    /// the same screen counts none.
    #[test]
    fn a_frame_that_changes_nothing_counts_no_cells() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::widgets::Paragraph;
        let mut terminal = Terminal::new(Counted::new(TestBackend::new(10, 2), false)).unwrap();
        let draw = |terminal: &mut Terminal<Counted<TestBackend>>, text: &str| {
            terminal.draw(|frame| frame.render_widget(Paragraph::new(text), frame.area())).unwrap();
            terminal.backend_mut().take_cells().0
        };
        assert!(draw(&mut terminal, "hello") > 0);
        assert_eq!(draw(&mut terminal, "hello"), 0);
        assert_eq!(draw(&mut terminal, "hellp"), 1);
        // Without the lever no flush is timed.
        assert_eq!(terminal.backend_mut().take_cells().1, Duration::ZERO);
    }

    /// A hidden window shown by its first present (Windows) is first seen
    /// at that present: the repaint the show asks for comes a frame later
    /// and is not it. A frame that drew no cell presented nothing.
    #[test]
    fn a_window_shown_by_its_present_is_seen_at_that_present() {
        let mut stats = Stats::new(PathBuf::new());
        stats.frame(0, false, false, Duration::ZERO, Duration::ZERO);
        assert_eq!(stats.first_present, None);
        stats.frame(3000, false, false, Duration::ZERO, Duration::ZERO);
        stats.seen_as_presented();
        assert!(stats.first_visible.is_some());
        assert_eq!(stats.first_visible, stats.first_present);
        stats.frame(3000, false, false, Duration::ZERO, Duration::ZERO);
        assert_eq!(stats.first_visible, stats.first_present);
    }

    /// A window that comes into view (macOS's `Occluded(false)`, or one
    /// shown at the deadline unpresented) is first seen at the next present
    /// after it, not at an unchanged frame and not at the one before.
    #[test]
    fn a_window_coming_into_view_is_seen_at_the_next_present() {
        let mut stats = Stats::new(PathBuf::new());
        stats.frame(3000, false, false, Duration::ZERO, Duration::ZERO);
        stats.visible();
        stats.frame(0, false, false, Duration::ZERO, Duration::ZERO);
        assert_eq!(stats.first_visible, None);
        stats.frame(3000, false, false, Duration::ZERO, Duration::ZERO);
        assert!(stats.first_visible.is_some_and(|seen| Some(seen) >= stats.first_present));
        // Shown with nothing presented yet: the first present is the one.
        let mut stats = Stats::new(PathBuf::new());
        stats.seen_as_presented();
        stats.frame(3000, false, false, Duration::ZERO, Duration::ZERO);
        assert_eq!(stats.first_visible, stats.first_present);
    }

    /// The window coming into view owes a present rather than repaint
    /// every cell (macOS's `Occluded(false)`): the frame that makes it
    /// changes no cell, and is still the one the player is first seen at.
    /// A frame that changed nothing and owed nothing is not.
    #[test]
    fn an_owed_present_is_a_present() {
        let mut stats = Stats::new(PathBuf::new());
        stats.frame(3000, false, false, Duration::ZERO, Duration::ZERO);
        let first = stats.first_present;
        stats.visible();
        stats.frame(0, false, false, Duration::ZERO, Duration::ZERO);
        assert_eq!(stats.first_visible, None);
        assert_eq!(stats.unchanged, 1);
        stats.frame(0, false, true, Duration::ZERO, Duration::ZERO);
        assert!(stats.first_visible.is_some_and(|seen| Some(seen) >= first));
        assert_eq!((stats.unchanged, stats.present_flush_ms.len()), (1, 2));
        assert_eq!(stats.first_present, first);
    }

    /// A screen drawn by egui alone (the setup wizard, a Library room in
    /// egui) hands the backend no cell, and its first frame is still the
    /// first present: the one a window made hidden is shown by and first
    /// seen at, whose frame half is the startup's first draw.
    #[test]
    fn a_first_frame_of_egui_alone_is_the_first_present() {
        let mut stats = Stats::new(PathBuf::new());
        stats.frame(0, true, false, Duration::ZERO, Duration::from_millis(9));
        assert!(stats.first_present.is_some());
        assert_eq!(stats.last_present, stats.first_present);
        stats.seen_as_presented();
        assert_eq!(stats.first_visible, stats.first_present);
        assert_eq!((stats.cells, stats.unchanged, stats.present_flush_ms.len()), (0, 0, 1));
        assert_eq!(stats.stages.last().map(|(name, _)| name.as_str()), Some("first_draw"));
    }

    /// A frame that painted egui and changed no cell presented (a hover's
    /// fade on the panel): it is not unchanged, its flush is a present's,
    /// and a window that came into view is first seen at it. A frame that
    /// painted nothing and owed nothing still is unchanged.
    #[test]
    fn a_frame_of_egui_alone_is_not_unchanged() {
        let mut stats = Stats::new(PathBuf::new());
        stats.frame(3000, false, false, Duration::ZERO, Duration::ZERO);
        let first = stats.first_present;
        stats.visible();
        stats.frame(0, true, false, Duration::ZERO, Duration::ZERO);
        assert_eq!((stats.frames, stats.unchanged, stats.present_flush_ms.len()), (2, 0, 2));
        assert!(stats.first_visible.is_some_and(|seen| Some(seen) >= first));
        assert_eq!(stats.last_present, stats.first_visible);
        assert_eq!(stats.first_present, first);
        stats.frame(0, false, false, Duration::ZERO, Duration::ZERO);
        assert_eq!((stats.unchanged, stats.present_flush_ms.len()), (1, 2));
    }

    /// A face that skipped its draw ran no pass, so with egui on screen the
    /// board says the frame painted none (`Board::end_frame`): the skip
    /// counts as skipped and unchanged, and presented nothing, as the
    /// window tells the lever of it.
    #[test]
    fn a_skipped_frame_with_egui_on_screen_is_skipped() {
        use ratatui::layout::Rect;
        use super::super::covers::Board;
        use super::super::panel::{Cells, Paint};
        let board = Board::default();
        let grid = Rect::new(0, 0, 100, 30);
        let mut stats = Stats::new(PathBuf::new());
        board.begin_frame();
        board.panel_drawn(grid, Cells::opening(grid), Paint::default());
        board.chrome_drawn(grid, Paint::default());
        board.end_frame(true);
        stats.frame(0, board.panel_painted(), false, Duration::ZERO, Duration::ZERO);
        board.begin_frame();
        board.end_frame(false);
        stats.skipped();
        stats.frame(0, board.panel_painted(), false, Duration::ZERO, Duration::ZERO);
        assert_eq!((stats.frames, stats.skipped, stats.unchanged), (2, 1, 1));
        assert_eq!(stats.present_flush_ms.len(), 1);
    }

    /// A present the surface refuses stays owed, and each frame drawn to
    /// retry it paints egui again (a window occluded on macOS, about ten
    /// a second): those retries presented nothing and are unchanged. The
    /// frame that asked first is the first present, and the retry that
    /// goes through is one more, counted once.
    #[test]
    fn a_retry_of_a_refused_present_is_unchanged() {
        let mut stats = Stats::new(PathBuf::new());
        let frame = |stats: &mut Stats, owed: bool, still_owed: bool| {
            let painted = painted_presented(true, owed, still_owed);
            stats.frame(0, painted, owed && !still_owed, Duration::ZERO, Duration::ZERO);
        };
        frame(&mut stats, false, true);
        let first = stats.first_present;
        assert!(first.is_some());
        for _ in 0..3 {
            frame(&mut stats, true, true);
        }
        assert_eq!((stats.frames, stats.unchanged, stats.present_flush_ms.len()), (4, 3, 1));
        assert_eq!(stats.last_present, first);
        frame(&mut stats, true, false);
        assert_eq!((stats.frames, stats.unchanged, stats.present_flush_ms.len()), (5, 3, 2));
        assert_eq!(stats.first_present, first);
        // A frame painted with nothing owed presents, as before.
        assert!(painted_presented(true, false, false));
        assert!(!painted_presented(false, false, false));
    }
}
