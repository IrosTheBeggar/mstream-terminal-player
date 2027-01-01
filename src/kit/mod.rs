//! The mStream Terminal UI Kit — the shipped counterpart of
//! `docs/ui-kit.md` (and the design canvas it links). The setup wizard
//! is the first consumer; any new ratatui surface in this project builds
//! its screens from these parts.
//!
//! The heart is [`Surface`]: a per-frame interaction registry (click
//! rects, tooltip rects, scrollbar geometry) plus the cross-frame input
//! state (pointer, tooltip dwell, scrollbar capture and hold-repeat),
//! generic over the screen's own action enum. Widgets are free functions
//! that draw AND register: a screen's render pass calls
//! [`Surface::begin_frame`], draws its widgets, and its event loop asks
//! the surface what a press hit, what a drag means, and when a held
//! arrow fires again.
//!
//! Colors come from [`theme`] — the kit's FIXED palette (a truecolor →
//! 256 → named-ANSI ladder plus the OSC 11 ground lease). The player's
//! adaptive `ui::Theme` is deliberately not part of the kit.
//!
//! Frames reach the terminal through [`frames`]: whole, in one write, and
//! shown at once. Every full-screen page starts with its `init`, and waits
//! between frames at the pace [`pace`] sets.
//!
//! A press-drag that means something other than moving a thumb (marking a
//! run of log lines) goes through a drag region ([`Surface::drag_region`]):
//! it is told the press, every move while the button is held and the
//! release, wherever the pointer lands, and holds the pointer the way a
//! thumb drag does, so hover never wanders onto what the hand passes over.
//! Text leaves through [`clipboard`], whose routes follow where the player
//! runs; [`os`] names that place as data a test can hand in.

// The design spec's board mocks and the matcher the GUI's board tests use.
#[cfg(test)]
pub(crate) mod boards;
pub mod clipboard;
pub mod frames;
pub mod os;
pub mod pace;
pub mod theme;

use std::rc::Rc;
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{MouseButton, MouseEventKind};
use ratatui::crossterm::execute;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState,
};

use theme::th;

/// How long the pointer rests on a tip target before the tooltip shows.
pub const TIP_DELAY: Duration = Duration::from_millis(500);
/// Tooltip text wraps at this many cells.
pub const TIP_WRAP: usize = 40;
/// Hold-to-repeat on scrollbar arrows: the pause before repeating, then
/// the step cadence (clamped by the consumer's event-loop tick).
pub const ARROW_DELAY: Duration = Duration::from_millis(400);
pub const ARROW_REPEAT: Duration = Duration::from_millis(60);
/// A release this soon after a bar press is a PHANTOM: Apple Terminal
/// reports every press as an instant click (press+release in the same
/// millisecond), sends motion-while-held as plain Moved, and re-clicks
/// at the physical release — holds are invisible to it. A phantom
/// release downgrades the capture to a SOFT one instead of ending it.
/// In the dialect ([`EchoFilter`]) a release this soon after ANY left
/// press makes the press an instant pair, whose release echo is due.
pub const PHANTOM_RELEASE: Duration = Duration::from_millis(150);
/// The caret's blink: half a second on, half a second off (the desktop
/// editors' rate), counted from the last key or click so a caret that just
/// moved is always seen.
pub const CARET_BLINK: Duration = Duration::from_millis(500);
/// The soft capture holds while motion stays within this many cells of
/// the press; travelling beyond it resumes normal hover. The release echo
/// (below) is swallowed whenever it lands this near its click.
pub const SOFT_RADIUS: u16 = 2;
/// How long Apple Terminal's release echo is awaited ANYWHERE on the
/// screen once a click arrived as an instant pair. The echo comes at the
/// physical release, wherever the hand has gone meanwhile (the motion of
/// a held button arrives as plain moves), so a press that wandered off
/// its control, or a drag the dialect cannot report, ends far from where
/// it began. A click is held for a fraction of a second, a hesitant one
/// for under one, so two seconds covers every release a hand makes as
/// part of a click while bounding what a lost echo (the focus left
/// mid-hold, the terminal dropped it) can cost: at most the one click it
/// mistakes for the echo, within this wait or within [`SOFT_RADIUS`] of
/// the press. Near the press the echo is swallowed however late it comes:
/// a press held in place for a long while is still one click.
pub const ECHO_WAIT: Duration = Duration::from_secs(2);

/// Whether this process's terminal speaks Apple Terminal's mouse dialect
/// (the [`EchoFilter`]'s gate): `TERM_PROGRAM=Apple_Terminal`, the mark
/// Terminal.app sets for the programs it runs, mapped by the launcher
/// log's own host naming ([`crate::instance::host_from_env`]) and read
/// once. ssh does not forward the variable and a multiplexer writes its
/// own name over it, so the dialect is assumed only where Terminal.app
/// itself reports the mouse to the player. A native window is never in
/// it, whatever terminal started it: its shell leaves the flag off.
pub fn apple_dialect() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dialect_from_env(|name| std::env::var(name).ok()))
}

/// [`apple_dialect`]'s answer for a given environment, so a test can ask
/// it of each terminal without setting variables every test would see.
pub fn dialect_from_env(get: impl Fn(&str) -> Option<String>) -> bool {
    crate::instance::host_from_env(get) == "apple-terminal"
}

/// Apple Terminal's release echo, swallowed whole. That terminal reports a
/// left press as an INSTANT click pair (the press and its release in the
/// same millisecond), the motion of the still-held button as plain moves,
/// and the PHYSICAL release as a second click pair where the hand let go
/// (probed, 470.2). Taken as it comes, every click there is two: a row's
/// `[⋯]` opens its sheet and the echo then clicks whatever the sheet drew
/// under the pointer; a list hung from a click is closed by the echo's
/// press on its own catcher. In the dialect a host asks this filter first
/// about every mouse event, before any page owner, grip or surface reads
/// it, and drops the ones it claims.
///
/// The rule: a left press passes and is watched; its release passing
/// within [`PHANTOM_RELEASE`] makes it an instant pair, and the pair now
/// awaits its echo. The next left press is that echo when it lands within
/// [`SOFT_RADIUS`] of the pair (at any time) or anywhere within
/// [`ECHO_WAIT`] — it is swallowed, and so is the release that follows it.
/// A press far away after the wait is a real one. After the echo the next
/// pair is real again: two quick clicks are pair, echo, pair, echo, and
/// each acts once. A press whose release came late (an honest terminal's
/// slow click) awaits nothing. Nothing else is ever claimed — moves, the
/// wheel, the other buttons pass untouched.
///
/// Off (every other terminal, and the native window), it claims nothing:
/// a trackpad tap in iTerm2 or Ghostty can be a near-instant pair with NO
/// echo, and a second click or a double click after it is real.
#[derive(Debug, Clone, Copy, Default)]
pub struct EchoFilter {
    on: bool,
    state: EchoState,
}

/// Where the [`EchoFilter`] stands between events.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum EchoState {
    /// No click awaits anything.
    #[default]
    Idle,
    /// A left press passed, at `at` when `since`: its release says whether
    /// it was an instant pair.
    Pressed { at: Position, since: Instant },
    /// An instant pair passed: the hand is still down, and its release's
    /// echo pair is due.
    Awaiting { at: Position, since: Instant },
    /// The echo's press was swallowed; its release will be too.
    Swallowing,
}

impl EchoFilter {
    /// A filter in the dialect (`on`), or one that claims nothing.
    pub fn new(on: bool) -> Self {
        EchoFilter { on, state: EchoState::Idle }
    }

    /// Whether `kind` at `at` is the release echo's press or its release:
    /// `true` means the host drops the event, whole, before anything else
    /// reads it.
    pub fn swallow(&mut self, kind: MouseEventKind, at: Position) -> bool {
        if !self.on {
            return false;
        }
        match kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let EchoState::Awaiting { at: origin, since } = self.state {
                    let near = at.x.abs_diff(origin.x) <= SOFT_RADIUS && at.y.abs_diff(origin.y) <= SOFT_RADIUS;
                    if near || since.elapsed() < ECHO_WAIT {
                        self.state = EchoState::Swallowing;
                        return true;
                    }
                }
                // Anything else is a real press, watched for its pair.
                self.state = EchoState::Pressed { at, since: Instant::now() };
                false
            }
            MouseEventKind::Up(MouseButton::Left) => match self.state {
                EchoState::Swallowing => {
                    self.state = EchoState::Idle;
                    true
                }
                EchoState::Pressed { at: origin, since } => {
                    self.state = if since.elapsed() < PHANTOM_RELEASE {
                        EchoState::Awaiting { at: origin, since: Instant::now() }
                    } else {
                        EchoState::Idle
                    };
                    false
                }
                EchoState::Idle | EchoState::Awaiting { .. } => false,
            },
            _ => false,
        }
    }

    /// Whether a click's echo is due — a test's view of the state.
    #[cfg(test)]
    pub fn awaiting(&self) -> bool {
        matches!(self.state, EchoState::Awaiting { .. })
    }

    /// Age the filter's clock, so a test sees a slow release or a long
    /// wait without sleeping through either.
    #[cfg(test)]
    pub fn backdate(&mut self, by: Duration) {
        match &mut self.state {
            EchoState::Pressed { since, .. } | EchoState::Awaiting { since, .. } => {
                if let Some(earlier) = since.checked_sub(by) {
                    *since = earlier;
                }
            }
            EchoState::Idle | EchoState::Swallowing => {}
        }
    }
}

// ── Styles ───────────────────────────────────────────────────────────────────

pub fn accent() -> Style {
    Style::default().fg(th().accent)
}
pub fn dim() -> Style {
    Style::default().fg(th().dim)
}
pub fn bold() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

// ── The interaction surface ──────────────────────────────────────────────────

/// A registered scrollbar: geometry plus the actions its parts emit.
/// `above` is how many clicks were registered before it, its own cells
/// among them, so a press can tell a click drawn over it (a menu's
/// catcher, a modal's guard), which takes the press instead, as a drag
/// region's mark does.
struct BarReg<A> {
    rect: Rect,
    above: usize,
    max_scroll: usize,
    step_back: A,
    step_fwd: A,
    jump: Box<dyn Fn(usize) -> A>,
}

/// What a drag region is told: the press that took it, each move while
/// the button is held (wherever the pointer is by then), and the release
/// (wherever that lands, inside the region or not).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Press,
    Drag,
    Release,
}

/// A registered drag region. `above` is how many clicks were registered
/// before it, so a press can tell the clicks drawn under it (the focus
/// click it shares the rows with) from those drawn over it (a menu's
/// catcher, a modal), which take the press instead.
struct RegionReg<A> {
    rect: Rect,
    above: usize,
    act: Rc<dyn Fn(Grip, Position) -> A>,
}

/// A part of the screen measured in cells, its edges inside one where a page
/// that is drawn in points has them: the foot of a field and the first row under
/// it may share a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl From<Rect> for Patch {
    fn from(cells: Rect) -> Patch {
        let [left, top, right, bottom] = [cells.left(), cells.top(), cells.right(), cells.bottom()].map(f32::from);
        Patch { left, top, right, bottom }
    }
}

impl Patch {
    /// Whether the point at column `x` and row `y` is on it, half a cell past a
    /// cell's edges being its middle.
    // Only the window asks: its pointer is on a pixel, a terminal's in a cell.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn holds(&self, (x, y): (f32, f32)) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }

    fn union(self, other: Patch) -> Patch {
        Patch {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

/// The middle of a cell, as [`Patch::holds`] takes it.
#[cfg(test)]
pub(crate) fn middle_of(cell: Position) -> (f32, f32) {
    (f32::from(cell.x) + 0.5, f32::from(cell.y) + 0.5)
}

/// The per-screen interaction state. Rebuild the registries every frame
/// ([`Surface::begin_frame`], then widget calls); the input state
/// (pointer, dwell, capture) lives across frames.
pub struct Surface<A> {
    /// Everything clickable this frame, in draw order — the LAST drawn
    /// rect wins a hit, which is what puts overlays above screens.
    pub clicks: Vec<(Rect, A)>,
    /// Tooltip targets, rebuilt each frame like `clicks`. A rect here is
    /// NOT necessarily clickable (disabled controls register a tip — the
    /// reason they're disabled — without registering a click).
    pub tips: Vec<(Rect, String)>,
    /// Where the mouse last was, for hover styling. None until it moves.
    /// Screens may stash-and-clear it to make a layer inert (the modal
    /// pattern), restoring afterwards.
    pub pointer: Option<Position>,
    /// The tip target the pointer is resting on, and since when.
    dwell: Option<(Rect, String, Instant)>,
    /// The frame last drawn showed a ripe tooltip of a target it no longer
    /// has, or of one whose words are others now ([`Surface::dwell_tick`]):
    /// the next one takes it down, or says the new ones.
    tip_gone: bool,
    bars: Vec<BarReg<A>>,
    /// An active thumb drag: index into this frame's `bars`.
    drag: Option<usize>,
    /// This frame's drag regions, rebuilt each frame like `bars`.
    regions: Vec<RegionReg<A>>,
    /// The region a press took, held until the release. It keeps its own
    /// handle on the region's act rather than an index, because the drag
    /// outlives the frame it began in and the next frame may not draw the
    /// region at all.
    gripped: Option<Rc<dyn Fn(Grip, Position) -> A>>,
    /// A held ▲/▼ endcap: (bar index, direction, when the next step fires).
    arrow_hold: Option<(usize, i8, Instant)>,
    /// Where and when the current bar interaction was armed.
    armed: Option<(Position, Instant)>,
    /// A soft capture left behind by a phantom release: hover stays
    /// suppressed near this press until the pointer genuinely leaves.
    soft_origin: Option<Position>,
    /// Apple Terminal's release echo, swallowed before anything reads it
    /// (off unless the host's terminal speaks the dialect).
    echo: EchoFilter,
    /// The soft capture's release re-click was already swallowed as the
    /// echo: a press near the bar after it is a real press, never a
    /// second phantom. Only the echo filter sets it, so outside the
    /// dialect the soft capture swallows as it always did.
    reclick_echoed: bool,
    /// The footprints of everything drawn OVER the base layer this frame —
    /// modal frames, the header dropdown, the tooltip — and last frame's.
    /// A pixel surface beneath (a cover) consults last frame's, because
    /// the overlays draw after it: the terminal writer skips a picture's
    /// cells, so a cover an overlay touched draws as text until the frame
    /// after the overlay leaves, which repaints every cell it wrote. One
    /// frame behind on the way in is harmless — the overlay's `Clear`
    /// resets what it covers. Covers an overlay never touches stay pixels.
    overlays: Vec<Rect>,
    covered: Vec<Rect>,
    /// The overlays registered as a band round a window
    /// ([`Self::overlay_banded`]): the band's index among `overlays`, and
    /// the window inside it. Cleared with the overlays each frame.
    banded: Vec<(usize, Rect)>,
    /// Told of each overlay the moment it registers, while the frame is
    /// still drawing: the GUI window's cover board, which paints its
    /// pictures after the cells and so can stand one down on the very frame
    /// a modal opens over it, where the rule above leaves it painted over
    /// the modal for that frame. The order is the point: a cover placed
    /// before an overlay is under it, one placed after (the actions sheet's
    /// own header) is in it. `None` everywhere else, the terminal included,
    /// where nothing changes.
    overlay_watch: Option<Box<dyn Fn(Rect)>>,
    /// What a right click means where — a row's context verb (the
    /// track-actions contract's sheet). Rebuilt each frame like `clicks`.
    contexts: Vec<(Rect, A)>,
    /// Whether tooltips name the key that does the same (see
    /// [`Surface::tip_keyed`]). On by default — the wizard and the admin
    /// rooms always name theirs; the GUI player has a setting.
    pub key_hints: bool,
    /// The caret's blink clock: when a field last took input (the caret
    /// shows solid from then, the way every editor's does), and whether a
    /// field drew a caret this frame — the shell times its next frame to
    /// the flip. Blinking here rather than through the terminal's cursor
    /// because a terminal profile can veto a DECSCUSR blink, and a caret
    /// that may or may not blink is worse than one that always does.
    caret_since: Option<Instant>,
    caret_drawn: bool,
    /// When the last frame began — what [`Surface::stale`] measures the
    /// clocks above against.
    drawn_at: Option<Instant>,
    /// The cell the focused field drew its caret in this frame (blinked
    /// off or not), cleared with the registries like the frame's mark and
    /// again by every modal laid over the page (see [`Self::modal_over`]):
    /// it marks the field that has the keyboard, so a shell turns its
    /// input method and its paste on for it and floats the method's
    /// candidate list here. A field under a modal may still draw its caret
    /// (and keep the blink's clock), but the modal owns the keys.
    caret_at: Option<Position>,
    /// The rows that field narrows with every letter, noted as they are drawn
    /// ([`Self::note_narrowed`]) and cleared with `caret_at`.
    narrowed: Option<Patch>,
    /// How many times `caret_at` was set or cleared (see
    /// [`Self::caret_seq`]), wrapping.
    caret_seq: u32,
    /// What an input method is composing for the focused field and has
    /// not committed. Only a shell that receives composition outside the
    /// key stream sets it — the GUI's own window; a terminal composes in
    /// its own UI and sends the commit as keys — so it stays empty, and
    /// changes nothing, everywhere else (see [`input_display_composing`]).
    composition: String,
    /// How many times a layer dropped the registries this frame
    /// ([`Self::clear_registries`]), for the frame's [`Mark`]s.
    cleared: u32,
}

/// Where the registries stood at a moment of a frame: how many times a
/// layer had dropped them so far, and how many clicks and overlays there
/// were. A click's index from before a drop names some other layer's click
/// after it, so what was registered is asked of the surface by a mark,
/// never by a bare index (the GUI window's chrome, which egui draws after
/// the cells have registered what would stand over it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    cleared: u32,
    clicks: usize,
    overlays: usize,
}

impl<A> Default for Surface<A> {
    fn default() -> Self {
        Surface {
            clicks: Vec::new(),
            tips: Vec::new(),
            pointer: None,
            dwell: None,
            tip_gone: false,
            bars: Vec::new(),
            drag: None,
            regions: Vec::new(),
            gripped: None,
            arrow_hold: None,
            armed: None,
            soft_origin: None,
            echo: EchoFilter::default(),
            reclick_echoed: false,
            overlays: Vec::new(),
            covered: Vec::new(),
            banded: Vec::new(),
            overlay_watch: None,
            contexts: Vec::new(),
            key_hints: true,
            caret_since: None,
            caret_drawn: false,
            drawn_at: None,
            caret_at: None,
            narrowed: None,
            caret_seq: 0,
            composition: String::new(),
            cleared: 0,
        }
    }
}

impl<A: Clone> Surface<A> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a render pass: the registries empty, the input state stays,
    /// and last frame's overlay footprints become the ones to draw under.
    pub fn begin_frame(&mut self) {
        self.covered = std::mem::take(&mut self.overlays);
        self.banded.clear();
        self.clear_registries();
        self.cleared = 0;
        self.tip_gone = false;
        self.drawn_at = Some(Instant::now());
    }

    /// Where the registries stand now ([`Mark`]).
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn mark(&self) -> Mark {
        Mark { cleared: self.cleared, clicks: self.clicks.len(), overlays: self.overlays.len() }
    }

    /// No layer dropped the registries since `mark`: what was registered
    /// before it still stands.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn kept(&self, mark: Mark) -> bool {
        self.cleared == mark.cleared
    }

    /// The clicks registered after `mark`, in their order — every click
    /// there is, where a layer dropped the registries since.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn clicks_since(&self, mark: Mark) -> &[(Rect, A)] {
        if !self.kept(mark) {
            return &self.clicks;
        }
        self.clicks.get(mark.clicks..).unwrap_or_default()
    }

    /// The overlays registered after `mark`. Overlays are never dropped
    /// ([`Self::overlay`]), so a drop in between changes nothing here.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn overlays_since(&self, mark: Mark) -> &[Rect] {
        self.overlays.get(mark.overlays..).unwrap_or_default()
    }

    /// [`Self::overlays_since`] with each band given as the window inside
    /// it ([`Self::overlay_banded`]): what stands bright under a scrim that
    /// dims a band's cleared ground with the screen round it.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn windows_since(&self, mark: Mark) -> Vec<Rect> {
        let window = |at: usize, rect: Rect| {
            self.banded.iter().find(|(band, _)| *band == at).map_or(rect, |&(_, window)| window)
        };
        let from = mark.overlays;
        self.overlays_since(mark).iter().enumerate().map(|(i, &rect)| window(from + i, rect)).collect()
    }

    /// The click a press at `at` hits, the last registered there, when it
    /// was registered between `from` and `to` and nothing dropped the
    /// registries since `from`: what a press there would work of what drew
    /// between the two marks, with nothing drawn after over it.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn hit_between(&self, at: Position, from: Mark, to: Mark) -> Option<(Rect, A)> {
        if !self.kept(from) || to.cleared != from.cleared {
            return None;
        }
        let i = self.clicks.iter().rposition(|(rect, _)| rect.contains(at))?;
        (from.clicks..to.clicks).contains(&i).then(|| self.clicks[i].clone())
    }

    /// Whether the last frame is out of date on time alone, with nothing
    /// having happened: the caret it drew has blinked since, a tooltip has
    /// ripened since or lost its target in it, or an overlay came or went
    /// in it — the frame after one repaints the pictures beneath it (see
    /// `overlays`). A loop that skips unchanged frames draws when this says
    /// so (performance audit #102); anything else that changes a frame is
    /// an input, an answer or a timer of the loop's own.
    pub fn stale(&self) -> bool {
        let Some(drawn) = self.drawn_at else { return true };
        if self.tip_gone || self.overlays != self.covered {
            return true;
        }
        let now = Instant::now();
        if let Some((_, _, since)) = &self.dwell {
            let ripe = *since + TIP_DELAY;
            if drawn < ripe && ripe <= now {
                return true;
            }
        }
        self.caret_drawn && self.caret_on_at(drawn) != self.caret_on_at(now)
    }

    /// The caret's blink phase at `at`: on for the first half of each
    /// [`CARET_BLINK`] pair after the last touch, and always on before one.
    fn caret_on_at(&self, at: Instant) -> bool {
        self.caret_since.is_none_or(|since| {
            (at.saturating_duration_since(since).as_millis() / CARET_BLINK.as_millis()).is_multiple_of(2)
        })
    }

    /// Register something drawn over the base layer — its whole footprint,
    /// border included. Not cleared by [`Self::clear_registries`]: an
    /// overlay registers after the base layer's controls are dropped.
    pub fn overlay(&mut self, rect: Rect) {
        self.overlays.push(rect);
        if let Some(watch) = &self.overlay_watch {
            watch(rect);
        }
    }

    /// [`Self::overlay`] for a modal that clears its room's width on its
    /// rows: `band` is the overlay, what the covers stand down under and
    /// the window's chrome is cut round, and `window` the frame drawn
    /// inside it, which [`Self::windows_since`] gives in its place. A scrim
    /// cut round the band would leave a bright stripe of blank ground
    /// either side of the window.
    pub fn overlay_banded(&mut self, band: Rect, window: Rect) {
        self.banded.push((self.overlays.len(), window));
        self.overlay(band);
    }

    /// Have `watch` told of every overlay as it registers (see
    /// `overlay_watch`). Only the GUI's window watches.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn watch_overlays(&mut self, watch: impl Fn(Rect) + 'static) {
        self.overlay_watch = Some(Box::new(watch));
    }

    /// Whether an overlay stood over any part of `rect` LAST frame — the
    /// question a pixel surface asks before drawing pixels there.
    pub fn covered_last_frame(&self, rect: Rect) -> bool {
        self.covered.iter().any(|over| over.intersects(rect))
    }

    /// Whether this frame's overlays stand anywhere other than last
    /// frame's did: one opened, closed or moved. A pixel surface drew this
    /// frame by last frame's footprints, so a cover under a modal that just
    /// opened is still a picture painted over it, until the next frame
    /// draws it as text; a shell that sees this asks for that frame soon
    /// rather than at its idle poll.
    pub fn overlays_moved(&self) -> bool {
        self.overlays != self.covered
    }

    /// Whether an overlay OTHER than `own` stood over any part of `rect`
    /// last frame — the question a pixel surface INSIDE a modal asks: its
    /// own frame always covers it, and only something drawn over the modal
    /// (a tooltip, a second modal) makes its picture stand down.
    pub fn covered_last_frame_by_another(&self, rect: Rect, own: Rect) -> bool {
        self.covered.iter().any(|over| *over != own && over.intersects(rect))
    }

    /// [`Self::covered_last_frame_by_another`] for a modal whose footprint
    /// moves — its height follows its rows, its top may rise: none of `own`
    /// (this frame's footprint and last frame's) counts as another.
    pub fn covered_last_frame_by_other_than(&self, rect: Rect, own: &[Rect]) -> bool {
        self.covered.iter().any(|over| !own.contains(over) && over.intersects(rect))
    }

    /// Drop every registered rect — the modal-inertness move: a screen
    /// clears the base layer's registries before drawing the layer on
    /// top, so only the top layer's controls exist.
    pub fn clear_registries(&mut self) {
        self.cleared = self.cleared.wrapping_add(1);
        self.clicks.clear();
        self.tips.clear();
        self.bars.clear();
        self.regions.clear();
        self.contexts.clear();
        self.caret_drawn = false;
        self.caret_at = None;
        self.narrowed = None;
        self.caret_seq = self.caret_seq.wrapping_add(1);
    }

    /// Drop the tooltip targets registered so far, and nothing else: what a
    /// modal is laid over ripens no tip under it. Hiding the pointer while
    /// the screen beneath draws does not do it, for a target can register
    /// whether the pointer is on it or not, and the dwell ripens the first
    /// one registered under the pointer ([`Self::dwell_tick`]). Moves no
    /// [`Mark`], which counts clicks and overlays: the modal's own tips,
    /// registered after, ripen as ever.
    pub fn drop_tips(&mut self) {
        self.tips.clear();
    }

    /// A field took a key or a click: the caret shows solid from now.
    pub fn caret_touch(&mut self) {
        self.caret_since = Some(Instant::now());
    }

    /// Whether the caret is ON at this instant — a field asks as it draws
    /// (see [`input_display_blink`]). A caret never touched is on. Marks
    /// the frame as one with a caret, for [`Self::caret_next_flip`].
    pub fn caret(&mut self) -> bool {
        self.caret_drawn = true;
        self.caret_on_at(Instant::now())
    }

    /// How long until the drawn caret flips, if one drew this frame — the
    /// shell shortens its poll to land the next frame ON the flip, so the
    /// blink is crisp instead of a poll tick late.
    pub fn caret_next_flip(&self) -> Option<Duration> {
        if !self.caret_drawn {
            return None;
        }
        let elapsed = self.caret_since.map_or(0, |since| since.elapsed().as_millis());
        let into = elapsed % CARET_BLINK.as_millis();
        Some(Duration::from_millis((CARET_BLINK.as_millis() - into) as u64))
    }

    /// The focused field says where it drew its caret this frame — or
    /// where it would, for a field that shows a placeholder until the
    /// first key yet takes the keys all the same.
    pub fn note_caret(&mut self, at: Position) {
        self.caret_at = Some(at);
        self.caret_seq = self.caret_seq.wrapping_add(1);
    }

    /// The cell of the field with the keyboard this frame, if one has it:
    /// a field drawn in the topmost layer. None while a modal with no
    /// field of its own is up over a page's focused field.
    // The GUI window places its IME box here, and the GUI's Admin tab
    // lifts a hosted room's onto its own surface in every build.
    pub fn caret_at(&self) -> Option<Position> {
        self.caret_at
    }

    /// A modal is laid over what drew so far: the keys are the modal's
    /// from here, so a field beneath stops counting as having them; one
    /// drawn inside the modal (after its frame) notes its caret again.
    /// The blink's flag stays, so a caret still showing beside the modal
    /// keeps its rhythm.
    pub fn modal_over(&mut self) {
        self.caret_at = None;
        self.narrowed = None;
        self.caret_seq = self.caret_seq.wrapping_add(1);
    }

    /// Rows of the list that the field with the keyboard narrows with every
    /// letter, as this frame draws them: a row, or all of them at once.
    pub fn note_narrowed(&mut self, rows: impl Into<Patch>) {
        let rows = rows.into();
        self.narrowed = Some(self.narrowed.map_or(rows, |noted| noted.union(rows)));
    }

    /// Those rows, all of them, while a field has the keyboard.
    pub fn narrowed(&self) -> Option<Patch> {
        self.caret_at.and(self.narrowed)
    }

    /// How many times the caret's cell was set or cleared: by a field's
    /// note, by a modal laid over it, by a layer dropping the registries
    /// (each frame's beginning among them), wrapping at the top. A host that
    /// noted a caret before the layers that draw after it can tell whether
    /// any of them touched it since (the GUI window's Files room, whose face
    /// egui draws after every modal of the frame).
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn caret_seq(&self) -> u32 {
        self.caret_seq
    }

    /// The input method's uncommitted text, or none (empty).
    // Only the GUI window has an input method to report (and the tests);
    // the GUI's Admin tab hands the GUI's on to a hosted room in every
    // build, where it is always empty but in the window.
    pub fn set_composition(&mut self, text: &str) {
        if self.composition != text {
            self.composition.clear();
            self.composition.push_str(text);
        }
    }

    pub fn composition(&self) -> &str {
        &self.composition
    }

    /// Age the blink clock, so a test can see the other phase.
    #[cfg(test)]
    pub fn caret_backdate(&mut self, by: Duration) {
        self.caret_since = Instant::now().checked_sub(by);
    }

    /// An arrow held down, as a press on one arms it, so a test can see
    /// the hold end.
    #[cfg(test)]
    pub fn hold_arrow(&mut self) {
        self.arrow_hold = Some((0, 1, Instant::now() + ARROW_DELAY));
    }

    /// Whether a scrollbar arrow is held or its thumb dragged.
    #[cfg(test)]
    pub fn holding(&self) -> bool {
        self.drag.is_some() || self.arrow_hold.is_some()
    }

    /// Register what a right click on `rect` does. The last registered
    /// wins a hit, as with clicks.
    pub fn context(&mut self, rect: Rect, act: A) {
        self.contexts.push((rect, act));
    }

    pub fn hit_context(&self, at: Position) -> Option<A> {
        self.contexts.iter().rev().find(|(rect, _)| rect.contains(at)).map(|(_, act)| act.clone())
    }

    /// Register a clickable rect.
    pub fn click(&mut self, rect: Rect, act: A) {
        self.clicks.push((rect, act));
    }

    /// Register a tooltip target.
    pub fn tip(&mut self, rect: Rect, text: impl Into<String>) {
        self.tips.push((rect, text.into()));
    }

    /// A tooltip whose text ends in ` — key`, the key that does the same:
    /// registered whole while the surface names keys, cut at the dash when
    /// it does not. The dash is the one this family writes its key tails
    /// with, so a tip with a sentence after a dash registers through
    /// [`Surface::tip`] instead.
    pub fn tip_keyed(&mut self, rect: Rect, text: impl Into<String>) {
        let text = text.into();
        let text = if self.key_hints {
            text
        } else {
            text.rsplit_once(" — ").map_or(text.clone(), |(label, _)| label.to_string())
        };
        self.tips.push((rect, text));
    }

    /// What a press at `at` hits — the last-drawn matching rect.
    pub fn hit(&self, at: Position) -> Option<A> {
        self.clicks.iter().rev().find(|(rect, _)| rect.contains(at)).map(|(_, act)| act.clone())
    }

    /// Whether the pointer rests in `rect` — the test every control asks
    /// before choosing its color.
    pub fn hovers(&self, rect: Rect) -> bool {
        self.pointer.is_some_and(|p| rect.contains(p))
    }

    /// True while the pointer is over anything clickable — drives the
    /// OSC 22 hand cursor.
    pub fn hovering_clickable(&self) -> bool {
        self.pointer.is_some_and(|p| self.clicks.iter().any(|(rect, _)| rect.contains(p)))
    }

    /// A pointer move (`Moved` or `Drag` — terminals differ on which
    /// they send mid-press). A scrollbar interaction CAPTURES the mouse:
    /// while an arrow is held or the thumb dragged, sub-cell hand tremor
    /// must not retarget hover onto whatever sits beside the 1-cell bar.
    /// A SOFT capture (after a phantom release) suppresses hover only
    /// near the press, until the pointer genuinely travels away.
    /// A drag region's grip captures too: the hand sweeping across the
    /// page must not light up every control it passes over.
    pub fn motion(&mut self, at: Position) {
        if self.drag.is_some() || self.arrow_hold.is_some() || self.gripped.is_some() {
            return;
        }
        if let Some(origin) = self.soft_origin {
            let near = at.x.abs_diff(origin.x) <= SOFT_RADIUS
                && at.y.abs_diff(origin.y) <= SOFT_RADIUS;
            if near {
                return;
            }
            self.soft_origin = None;
        }
        self.pointer = Some(at);
    }

    /// A press begins. Returns `false` for the phantom RE-CLICK Apple
    /// Terminal emits at the physical release of a hold: it lands near
    /// the original press (inside the soft radius) but off every bar —
    /// the screen must swallow it entirely. A press on a bar, or beyond
    /// the radius, is a real interaction and ends the soft capture.
    ///
    /// In Apple Terminal's dialect the re-click never reaches here: the
    /// echo filter ([`Self::swallow_echo`]) took it first, so a press near
    /// the bar after it is a real one and ends the soft capture.
    pub fn begin_press(&mut self, at: Position) -> bool {
        if let Some(origin) = self.soft_origin {
            let near = at.x.abs_diff(origin.x) <= SOFT_RADIUS
                && at.y.abs_diff(origin.y) <= SOFT_RADIUS;
            let on_bar = self.bars.iter().any(|b| b.rect.contains(at));
            if near && !on_bar && !self.reclick_echoed {
                return false;
            }
            self.soft_origin = None;
        }
        self.pointer = Some(at);
        true
    }

    /// Speak Apple Terminal's mouse dialect, or not: the host's terminal
    /// says ([`apple_dialect`]), so the terminal shells set it and the
    /// native window never does. Off by default.
    pub fn set_echo_dialect(&mut self, on: bool) {
        self.echo = EchoFilter::new(on);
    }

    /// Whether this mouse event is the release echo's press or release
    /// ([`EchoFilter`]): the host asks it first, before any page owner,
    /// grip or the surface's own press reads the event, and drops the
    /// event whole on `true`. Always `false` outside the dialect.
    pub fn swallow_echo(&mut self, kind: MouseEventKind, at: Position) -> bool {
        let swallowed = self.echo.swallow(kind, at);
        if swallowed && matches!(kind, MouseEventKind::Down(_)) {
            self.reclick_echoed = true;
        }
        swallowed
    }

    /// Age the echo filter's clock (see [`EchoFilter::backdate`]).
    #[cfg(test)]
    pub fn echo_backdate(&mut self, by: Duration) {
        self.echo.backdate(by);
    }

    /// A press on a scrollbar arms its interaction: endcap rows arm
    /// hold-to-repeat (the press itself already stepped via the cell's
    /// registered act), track rows arm a thumb drag. Call after the hit
    /// was dispatched. The bar is the last drawn under the press, as the
    /// hit is the last drawn click; a click registered after it over the
    /// same point took the press instead (an open menu's catcher, a
    /// modal's guard), and nothing arms: a press that closes a modal, or
    /// that a modal swallows, never starts the list beneath it scrolling,
    /// for every screen at once.
    pub fn arm_bars(&mut self, at: Position) {
        let Some(i) = self.bars.iter().rposition(|b| b.rect.contains(at)) else { return };
        let over = self.clicks.get(self.bars[i].above..).unwrap_or_default();
        if over.iter().any(|(rect, _)| rect.contains(at)) {
            return;
        }
        self.armed = Some((at, Instant::now()));
        let rect = self.bars[i].rect;
        if at.y == rect.y {
            self.arrow_hold = Some((i, -1, Instant::now() + ARROW_DELAY));
        } else if at.y == rect.y + rect.height - 1 {
            self.arrow_hold = Some((i, 1, Instant::now() + ARROW_DELAY));
        } else {
            self.drag = Some(i);
        }
    }

    /// The button lifted: the hard capture ends. A release arriving
    /// within [`PHANTOM_RELEASE`] of arming is Apple Terminal's instant
    /// click — the physical hold is still going, so a SOFT capture keeps
    /// hover pinned near the press (repeat and drag stay off: with holds
    /// invisible, a repeat could never be stopped). A drag region's grip
    /// ends here too, untold, so a host that only ever calls this never
    /// leaves one behind; [`Self::release_at`] is the call that tells it.
    pub fn release(&mut self) {
        if let Some((origin, when)) = self.armed.take() {
            if when.elapsed() < PHANTOM_RELEASE {
                self.soft_origin = Some(origin);
                self.reclick_echoed = false;
            }
        }
        self.drag = None;
        self.arrow_hold = None;
        self.gripped = None;
    }

    /// Register a drag region: a rect where a press-drag means something
    /// of the screen's own, told through `act` (see [`Grip`]). Registered
    /// every frame, like a scrollbar. It is transparent to clicks: [`Self::hit`]
    /// still returns the click under it, so the rows it covers can keep a
    /// click of their own (the one that focuses them).
    pub fn drag_region(&mut self, rect: Rect, act: impl Fn(Grip, Position) -> A + 'static) {
        self.regions.push(RegionReg { rect, above: self.clicks.len(), act: Rc::new(act) });
    }

    /// A press on a drag region takes it: the region is told the press and
    /// holds the pointer until the release. Call after the hit was
    /// dispatched, like [`Self::arm_bars`]. A click registered after the
    /// region over the same point wins instead (an open menu's catcher, a
    /// modal), and the answer is `None`. A region never arms the phantom
    /// soft capture: its drag is a gesture of the hand, not a hold to
    /// repeat, so a quick click on it leaves hover free.
    pub fn arm_region(&mut self, at: Position) -> Option<A> {
        let region = self.regions.iter().rev().find(|r| r.rect.contains(at))?;
        let over = self.clicks.get(region.above..).unwrap_or_default();
        if over.iter().any(|(rect, _)| rect.contains(at)) {
            return None;
        }
        let act = Rc::clone(&region.act);
        let press = act(Grip::Press, at);
        self.gripped = Some(act);
        Some(press)
    }

    /// Whether a drag region holds the pointer — the host's cue to keep
    /// every other pointer owner out until the release.
    pub fn gripping(&self) -> bool {
        self.gripped.is_some()
    }

    /// Whether a scrollbar interaction holds the pointer: an endcap held
    /// for its repeat, or the thumb dragged. A host that hands the pointer
    /// to a page of its own (the GUI's Admin room) keeps it from that page
    /// meanwhile, as it does while [`Self::gripping`], so the release comes
    /// back to the surface that armed the bar wherever the hand lets go.
    pub fn holding_bar(&self) -> bool {
        self.drag.is_some() || self.arrow_hold.is_some()
    }

    /// The button lifted at `at`: the gripped region is told the release,
    /// wherever it landed, and every capture ends as with [`Self::release`].
    /// `None` when no region was gripped.
    pub fn release_at(&mut self, at: Position) -> Option<A> {
        let act = self.gripped.take().map(|f| f(Grip::Release, at));
        self.release();
        act
    }

    /// The action a drag at `at` means: a gripped region told the move, or
    /// the thumb following the hand, if either is active.
    pub fn drag_action(&mut self, at: Position) -> Option<A> {
        if let Some(f) = &self.gripped {
            return Some(f(Grip::Drag, at));
        }
        let bar = self.bars.get(self.drag?)?;
        Some((bar.jump)(bar_jump(bar.rect, bar.max_scroll, at.y)))
    }

    /// The next step of a held arrow, once its clock says so. Call every
    /// event-loop pass; reschedules itself at [`ARROW_REPEAT`].
    pub fn hold_action(&mut self) -> Option<A> {
        let (i, delta, next) = self.arrow_hold?;
        if Instant::now() < next {
            return None;
        }
        let bar = self.bars.get(i)?;
        let act = if delta < 0 { bar.step_back.clone() } else { bar.step_fwd.clone() };
        self.arrow_hold = Some((i, delta, Instant::now() + ARROW_REPEAT));
        Some(act)
    }

    /// Advance the tooltip dwell: the timer survives while the pointer
    /// stays on the same tip rect, restarts on a new one, and dies the
    /// moment the pointer leaves. Call once per event-loop pass, after
    /// the frame was drawn.
    pub fn dwell_tick(&mut self) {
        let shown = self.ripe_tooltip().map(|(rect, text)| (rect, text.to_string()));
        let tip = self
            .pointer
            .and_then(|p| self.tips.iter().find(|(rect, _)| rect.contains(p)).cloned());
        self.dwell = match (tip, self.dwell.take()) {
            (Some((rect, text)), Some((prev, _, since))) if prev == rect => {
                Some((rect, text, since))
            }
            (Some((rect, text)), _) => Some((rect, text, Instant::now())),
            (None, _) => None,
        };
        self.tip_gone = shown.is_some_and(|(was, said)| {
            self.dwell.as_ref().is_none_or(|(rect, text, _)| *rect != was || *text != said)
        });
    }

    /// The tooltip to draw this frame, if the dwell has matured and the
    /// pointer still rests on its target: the dwell is advanced after the
    /// frame, so the frame a move draws would show the tip it just left.
    pub fn ripe_tooltip(&self) -> Option<(Rect, &str)> {
        let (rect, text, since) = self.dwell.as_ref()?;
        let resting = self.pointer.is_some_and(|p| rect.contains(p));
        (resting && since.elapsed() >= TIP_DELAY).then_some((*rect, text.as_str()))
    }

    /// Typing dismisses a tooltip (the dwell re-arms if the pointer just
    /// sits there, like native tooltips).
    pub fn dismiss_tooltip(&mut self) {
        self.dwell = None;
    }

    /// Age the tooltip dwell, so a test can see a ripe tooltip without
    /// waiting out [`TIP_DELAY`].
    #[cfg(test)]
    pub fn dwell_backdate(&mut self, by: Duration) {
        if let Some((_, _, since)) = &mut self.dwell
            && let Some(earlier) = since.checked_sub(by)
        {
            *since = earlier;
        }
    }

    fn register_bar(
        &mut self,
        rect: Rect,
        max_scroll: usize,
        step_back: A,
        step_fwd: A,
        jump: Box<dyn Fn(usize) -> A>,
    ) {
        self.bars.push(BarReg { rect, above: self.clicks.len(), max_scroll, step_back, step_fwd, jump });
    }
}

// ── Buttons ──────────────────────────────────────────────────────────────────

/// The kit's primary button: a 3-row Rounded frame, NO fill — the frame
/// color is the emphasis (the kit's chosen answer to the terminal's
/// button limits: a filled block cannot have rounded corners, so the
/// standard is the frame and the fills are documented alternatives).
/// Border and label share the color; hover brightens both to Cyan.
/// Disabled: everything DIM, no `▸` in the caller's label, no click rect,
/// no hover, no hand — a tip rect (pushed by the caller) says why.
/// `at.y` is the TOP row of the three. Returns the rect it drew into.
pub fn tall_button<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    at: Rect,
    label: &str,
    enabled: bool,
    act: A,
) -> Rect {
    let tone = |hovered: bool| match (enabled, hovered) {
        (false, _) => (th().dim, false),
        (true, true) => (th().bright, true),
        (true, false) => (th().accent, true),
    };
    tall_frame(frame, s, at, label, 2, tone, enabled.then_some(act))
}

/// The tall SECONDARY: the backward/neutral action beside a primary —
/// the same 3-row Rounded frame, everything DIM until hover brightens
/// border and label to Cyan (label BOLD on hover, like text buttons).
/// Never two primaries in a row group; a secondary is how the second
/// tall control stays honest.
pub fn tall_secondary<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    at: Rect,
    label: &str,
    act: A,
) -> Rect {
    let tone = |hovered: bool| if hovered { (th().bright, true) } else { (th().dim, false) };
    tall_frame(frame, s, at, label, 2, tone, Some(act))
}

/// The cells a [`tall_button`] or [`tall_secondary`] takes across for
/// `label` (two of padding a side and the border's two), measured as the
/// frame measures itself, so a caller anchoring one to a right edge puts
/// its x where the frame will end, not where a character count says.
pub fn tall_width(label: &str) -> u16 {
    width(label) as u16 + 6
}

/// The 3-row frame every tall control shares: the label with `pad` spaces
/// a side, a Rounded border and the label in one color, the label BOLD or
/// not — `tone` picks both from whether the pointer is in the frame — and
/// the click when `act` is given (none: disabled, no hover, no hand).
/// Returns the rect drawn into.
pub fn tall_frame<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    at: Rect,
    label: &str,
    pad: usize,
    tone: impl Fn(bool) -> (Color, bool),
    act: Option<A>,
) -> Rect {
    tall_frame_bordered(frame, s, at, label, pad, BorderType::Rounded, tone, act)
}

/// [`tall_frame`] with the border of the caller's choosing: the thick
/// border is how a control stands out from the rounded frames beside it
/// (the GUI player's transport).
#[allow(clippy::too_many_arguments)]
pub fn tall_frame_bordered<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    at: Rect,
    label: &str,
    pad: usize,
    border: BorderType,
    tone: impl Fn(bool) -> (Color, bool),
    act: Option<A>,
) -> Rect {
    let text = format!("{:pad$}{label}{:pad$}", "", "");
    // In cells, as the label is drawn: counting characters framed the
    // wizard's Japanese "続ける ▸" in eleven cells and cut it to "続け".
    let width = (self::width(&text) as u16 + 2).min(at.width);
    let rect = Rect { x: at.x, y: at.y, width, height: 3.min(at.height.max(1)) };
    let hovered = act.is_some() && s.hovers(rect);
    let (color, bold) = tone(hovered);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border)
        .border_style(Style::default().fg(color));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let label_style = if bold {
        Style::default().fg(color).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(color)
    };
    frame.render_widget(Paragraph::new(Span::styled(text, label_style)), inner);
    if let Some(act) = act {
        s.click(rect, act);
    }
    rect
}

/// The keyboard cursor on a framed control the pointer isn't in: the ring
/// redrawn in `style`, so the mark never steals the hover contract.
pub fn cursor_ring(frame: &mut Frame, rect: Rect, style: Style) {
    frame.render_widget(
        Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(style),
        rect,
    );
}

/// A one-line clickable button: draws itself, registers its click, and
/// lights up when the pointer is over it. Returns the rect it drew into.
pub fn button<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    at: Rect,
    label: &str,
    primary: bool,
    act: A,
) -> Rect {
    let text = format!("  {label}  ");
    // In cells, so a CJK label keeps its tail and a button chained off
    // this rect's right edge never lands on it.
    let width = (self::width(&text) as u16).min(at.width);
    let rect = Rect { x: at.x, y: at.y, width, height: 1 };
    let hovered = s.hovers(rect);
    let style = match (primary, hovered) {
        (true, true) => Style::default().fg(th().bright).add_modifier(Modifier::BOLD),
        (true, false) => Style::default().fg(th().accent).add_modifier(Modifier::BOLD),
        (false, true) => Style::default().fg(th().bright).add_modifier(Modifier::BOLD),
        (false, false) => dim(),
    };
    frame.render_widget(Paragraph::new(Span::styled(text, style)), rect);
    s.click(rect, act);
    rect
}

// ── Modals ───────────────────────────────────────────────────────────────────

pub fn modal_frame(
    frame: &mut Frame,
    area: Rect,
    width: u16,
    height: u16,
    title_color: Color,
) -> Rect {
    modal_frame_anchored(frame, area, width, height, height, title_color)
}

/// [`modal_frame`] on a screen with pixel surfaces beneath: the frame's
/// footprint is registered with the surface, so a cover it touches draws
/// as text (see [`Surface::overlay`]) and every other cover stays pixels.
pub fn modal_frame_on<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    area: Rect,
    width: u16,
    height: u16,
    title_color: Color,
) -> Rect {
    modal_frame_anchored_on(frame, s, area, width, height, height, title_color)
}

/// [`modal_frame_anchored`], registering its footprint like [`modal_frame_on`].
pub fn modal_frame_anchored_on<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    area: Rect,
    width: u16,
    height: u16,
    max_height: u16,
    title_color: Color,
) -> Rect {
    s.overlay(modal_rect(area, width, height, max_height));
    s.modal_over();
    modal_frame_anchored(frame, area, width, height, max_height, title_color)
}

/// Where a modal of this size sits: centred in `area` — wherever the area
/// starts, so a room hosted under another shell's bar keeps its modals
/// inside its own rect — and vertically as if `max_height` tall, so one
/// that grows keeps its top edge.
pub fn modal_rect(area: Rect, width: u16, height: u16, max_height: u16) -> Rect {
    let width = width.min(area.width.saturating_sub(4));
    let height = height.min(area.height.saturating_sub(2));
    let max_height = max_height.max(height).min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - max_height) / 2,
        width,
        height,
    }
}

/// Like [`modal_frame`], but vertically positioned as if the modal were
/// `max_height` tall: a modal whose height varies (a suggestion list)
/// keeps a FIXED top edge and grows downward — its input line never
/// jumps as content comes and goes.
pub fn modal_frame_anchored(
    frame: &mut Frame,
    area: Rect,
    width: u16,
    height: u16,
    max_height: u16,
    title_color: Color,
) -> Rect {
    frame_at(frame, modal_rect(area, width, height, max_height), title_color)
}

/// Wipe `rect` back to bare ground: `Clear`, then the fixed scheme's
/// ground repainted where the window's ground is owned — the first steps
/// of [`frame_at`], without the border. A letter two cells wide that
/// starts just left of `rect` and reaches into it goes too: a terminal
/// draws nothing in its second cell, so a border there had a hole. A shell
/// hosting another page's drawing calls it over whatever that page must
/// not have touched, so a row the page wrote past its area never reaches
/// the screen.
pub fn blank(frame: &mut Frame, rect: Rect) {
    frame.render_widget(Clear, rect);
    if let Some(x) = rect.x.checked_sub(1) {
        let buffer = frame.buffer_mut();
        for y in rect.top()..rect.bottom() {
            if let Some(cell) = buffer.cell_mut((x, y)).filter(|cell| width(cell.symbol()) > 1) {
                cell.set_symbol(" ");
            }
        }
    }
    // Clear resets cells to the terminal default — repaint the ground so
    // the interior matches the fixed scheme (when it is owned).
    if let Some(ground) = th().ground.filter(|_| theme::ground_owned()) {
        frame.render_widget(
            Block::default().style(Style::default().bg(ground).fg(th().text)),
            rect,
        );
    }
}

/// A frame where the caller puts it — a dropdown under its control, a
/// modal at its computed spot: wiped ([`blank`]), a Rounded border in
/// `color`. Returns the inner rect.
pub fn frame_at(frame: &mut Frame, rect: Rect, color: Color) -> Rect {
    blank(frame, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(color));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    inner
}

/// The modal's close control: `[X]` on the title row, right edge. Dim
/// until hovered, then BRIGHT — dismissal is neutral, unlike a row
/// remove's destructive red. Esc remains the keyboard path (the tip
/// says so — the same words on every modal in the family).
pub fn modal_close<A: Clone>(frame: &mut Frame, s: &mut Surface<A>, inner: Rect, act: A) {
    let rect = modal_close_plain(frame, s, inner, act);
    s.tip_keyed(rect, rust_i18n::t!("path_modal.tip_close").to_string());
}

/// The same `[X]` close control without a tooltip — the admin rooms' choice:
/// their controls carry no tips, the tips line names the keys.
pub fn modal_close_plain<A: Clone>(frame: &mut Frame, s: &mut Surface<A>, inner: Rect, act: A) -> Rect {
    let rect = Rect { x: inner.right().saturating_sub(3), y: inner.y, width: 3, height: 1 };
    let hovered = s.hovers(rect);
    let style = if hovered {
        Style::default().fg(th().bright).add_modifier(Modifier::BOLD)
    } else {
        dim()
    };
    frame.render_widget(Paragraph::new(Span::styled("[X]", style)), rect);
    s.click(rect, act);
    rect
}

// ── Scrolling ────────────────────────────────────────────────────────────────

/// Map a pointer row on a scrollbar to a scroll position: the track is
/// proportional, endcap rows clamp to the ends, and a single-cell track
/// lands midway.
pub fn bar_jump(bar: Rect, max_scroll: usize, y: u16) -> usize {
    let track_top = bar.y + 1;
    let span = bar.height.saturating_sub(2).max(1) as usize;
    if span == 1 {
        return max_scroll / 2;
    }
    let rel = y.saturating_sub(track_top).min(span as u16 - 1) as usize;
    (rel * max_scroll + (span - 1) / 2) / (span - 1)
}

/// Display width in cells — exactly what ratatui spends drawing `text`, so
/// budgets and cut points agree with the drawing: a CJK character is two
/// cells, ❤️ and 1️⃣ are two (their VS16 widens them), and a ZWJ family or
/// a skin-toned thumb is two, not the six or four its characters add up to.
///
/// The rule is ratatui's own (`Buffer::set_stringn`, ratatui-core 0.1):
/// the text is cut into extended graphemes, each takes its
/// [`grapheme_cells`], and the sum is the cells the buffer fills. Summing
/// per character instead counted ❤️ one cell narrower than it is drawn,
/// so a field or a clipped label ran a cell past its edge, and a family
/// four cells wider, so it was left out where it fit. One rule for both
/// flavours: the terminal paints by graphemes as the window does.
pub fn width(text: &str) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    if text.is_ascii() {
        // Every ASCII character is a grapheme of one cell, but for the
        // controls ratatui drops ("\r\n" is one grapheme, and dropped too).
        return text.bytes().filter(|b| !b.is_ascii_control()).count();
    }
    text.graphemes(true).map(grapheme_cells).sum()
}

/// One grapheme's cells, as ratatui's `set_stringn` takes them: a grapheme
/// holding a control character is dropped (no cells), and any other is its
/// `CellWidth` — `UnicodeWidthStr::width` (unicode-width 0.2) plus a cell
/// for each halfwidth (han)dakuten. A grapheme of no cells (a stray
/// combining mark at the start of the text) ratatui drops too.
pub fn grapheme_cells(grapheme: &str) -> usize {
    use ratatui::buffer::CellWidth;
    if grapheme.contains(char::is_control) {
        return 0;
    }
    usize::from(grapheme.cell_width())
}

/// A list viewport: given the row count, a row to reveal (a moved
/// keyboard cursor, or a fresh add), the wheel offset and the available
/// height → (first visible index, visible count). The wheel scrolls
/// freely; a reveal yanks the view to that row.
pub fn table_view(len: usize, reveal: Option<usize>, scroll: usize, avail: usize) -> (usize, usize) {
    if len == 0 || avail == 0 {
        return (0, 0);
    }
    let visible = avail.min(len);
    let mut first = scroll.min(len - visible);
    if let Some(row) = reveal {
        if row < first {
            first = row;
        } else if row >= first + visible {
            first = row + 1 - visible;
        }
    }
    (first, visible)
}

/// A list's viewport state, the table contract in one place: the wheel
/// offset, whether the next frame reveals the cursor (a keyboard move, a
/// fresh add; the wheel scrolls freely in between), and whether the
/// keyboard holds the cursor at all — the kit's list-cursor law. Stowed
/// (`held` false) is the resting state: no row is lit, and only a walking
/// key picks the cursor up; a row click or Esc puts it down again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListView {
    pub scroll: usize,
    pub reveal: bool,
    pub held: bool,
}

impl ListView {
    /// The viewport for this frame — [`table_view`] over `len` rows in
    /// `avail` cells, revealing `selected` (a drawn-row position) when a
    /// reveal was asked since the last frame — with the offset written back
    /// clamped.
    pub fn window(&mut self, len: usize, selected: Option<usize>, avail: usize) -> (usize, usize) {
        let reveal = std::mem::take(&mut self.reveal).then_some(selected).flatten();
        let (first, visible) = table_view(len, reveal, self.scroll, avail);
        self.scroll = first;
        (first, visible)
    }

    /// A wheel or page step; the next frame clamps it.
    pub fn step(&mut self, delta: i32) {
        self.scroll = self.scroll.saturating_add_signed(delta as isize);
    }

    /// A walking key: the keyboard takes the cursor, and the next frame
    /// brings it into view.
    pub fn pick_up(&mut self) {
        self.held = true;
        self.reveal = true;
    }

    /// Esc, a row click, a room opening: the keyboard's hand is down.
    pub fn stow(&mut self) {
        self.held = false;
    }

    /// The row to paint as the cursor: the list's own while the keyboard
    /// holds it, nothing otherwise. The viewport's reveal is not gated —
    /// it takes the real cursor, so a click's drill still shows its top.
    pub fn shown(&self, cursor: Option<usize>) -> Option<usize> {
        self.held.then_some(cursor).flatten()
    }
}

/// The kit scrollbar, fully live: endcaps step (and hold-repeat), track
/// cells jump proportionally, a track press arms a thumb drag, and the
/// bar brightens under the pointer. Draws only on overflow; registers
/// every cell and the bar geometry with the surface. The thumb is sized
/// by the bar's own rows, each of which is one of the list's.
#[allow(clippy::too_many_arguments)]
pub fn scroll_list<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    bar: Rect,
    len: usize,
    visible: usize,
    first: usize,
    step_back: A,
    step_fwd: A,
    jump: impl Fn(usize) -> A + 'static,
) {
    scroll_bar(frame, s, bar, len, visible, first, bar.height as usize, step_back, step_fwd, jump);
}

/// The kit scrollbar over items that may take more than one row each
/// (the Admin log's wrapped lines): [`scroll_list`] in every way, but the
/// thumb is sized by `visible` items of `len`, where a list's is sized by
/// the bar's rows. Its positions are items too, so a host that cannot
/// afford to count every item's rows keeps its bar in items.
#[allow(clippy::too_many_arguments)]
pub fn scroll_items<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    bar: Rect,
    len: usize,
    visible: usize,
    first: usize,
    step_back: A,
    step_fwd: A,
    jump: impl Fn(usize) -> A + 'static,
) {
    scroll_bar(frame, s, bar, len, visible, first, visible, step_back, step_fwd, jump);
}

/// The scrollbar both faces draw: `viewport` is what ratatui sizes the
/// thumb by, against the `len - visible` positions past the first.
#[allow(clippy::too_many_arguments)]
fn scroll_bar<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    bar: Rect,
    len: usize,
    visible: usize,
    first: usize,
    viewport: usize,
    step_back: A,
    step_fwd: A,
    jump: impl Fn(usize) -> A + 'static,
) {
    if len <= visible || visible == 0 {
        return;
    }
    let max_scroll = len - visible;
    let mut state =
        ScrollbarState::new(max_scroll + 1).position(first).viewport_content_length(viewport);
    let bar_hover = s.hovers(bar);
    let ends = if bar_hover { Style::default().fg(th().bright) } else { dim() };
    let thumb = if bar_hover {
        Style::default().fg(th().bright)
    } else {
        Style::default().fg(th().accent)
    };
    frame.render_stateful_widget(
        Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .track_symbol(Some("│"))
            .thumb_symbol("█")
            .begin_symbol(Some("▲"))
            .end_symbol(Some("▼"))
            .track_style(dim())
            .thumb_style(thumb)
            .begin_style(ends)
            .end_style(ends),
        bar,
        &mut state,
    );
    // The whole bar is live: track cells jump proportionally (rects
    // first, so the endcaps win their own cells), endcaps step.
    for ty in (bar.y + 1)..(bar.y + bar.height).saturating_sub(1) {
        s.click(Rect { x: bar.x, y: ty, width: 1, height: 1 }, jump(bar_jump(bar, max_scroll, ty)));
    }
    s.click(Rect { x: bar.x, y: bar.y, width: 1, height: 1 }, step_back.clone());
    s.click(
        Rect { x: bar.x, y: bar.y + bar.height - 1, width: 1, height: 1 },
        step_fwd.clone(),
    );
    s.register_bar(bar, max_scroll, step_back, step_fwd, Box::new(jump));
}

// ── Letter strip ─────────────────────────────────────────────────────────────

/// The strip's buckets: `#` then A–Z (library-rooms contract, clause 10).
pub const STRIP_BUCKETS: usize = 27;
/// Rows an alphabetical list needs before the strip shows — the record's
/// default threshold.
pub const STRIP_MIN_ROWS: usize = 25;

/// Which bucket a label files under: its first character uppercased when
/// that is A–Z, else `#` — digits, punctuation and any non-Latin initial,
/// the record's rule.
pub fn letter_bucket(label: &str) -> usize {
    match label.trim_start().chars().next().map(|c| c.to_ascii_uppercase()) {
        Some(c @ 'A'..='Z') => (c as u8 - b'A') as usize + 1,
        _ => 0,
    }
}

pub fn bucket_glyph(bucket: usize) -> char {
    if bucket == 0 { '#' } else { (b'A' + (bucket - 1) as u8) as char }
}

/// The nearest present bucket to `wanted` — itself when present — so a
/// click on a dim letter still lands somewhere; `None` when nothing is.
pub fn snap_bucket(present: &[bool; STRIP_BUCKETS], wanted: usize) -> Option<usize> {
    if present.get(wanted).copied().unwrap_or(false) {
        return Some(wanted);
    }
    (1..STRIP_BUCKETS as i32).find_map(|d| {
        let below = wanted as i32 - d;
        let above = wanted as i32 + d;
        if below >= 0 && present[below as usize] {
            Some(below as usize)
        } else if (above as usize) < STRIP_BUCKETS && present[above as usize] {
            Some(above as usize)
        } else {
            None
        }
    })
}

/// The strip's index over a list's labels, in list order: which buckets
/// are present, and the position of the first row in each.
pub fn letter_index<'a>(labels: impl IntoIterator<Item = &'a str>) -> ([bool; STRIP_BUCKETS], [usize; STRIP_BUCKETS]) {
    let mut present = [false; STRIP_BUCKETS];
    let mut first_of = [0usize; STRIP_BUCKETS];
    for (pos, label) in labels.into_iter().enumerate() {
        let bucket = letter_bucket(label);
        if !present[bucket] {
            present[bucket] = true;
            first_of[bucket] = pos;
        }
    }
    (present, first_of)
}

/// A row of `# A B … Z`: present letters live, absent ones dim, each a click
/// target whose jump snaps to the nearest present letter. Spaced when the
/// row has the width, packed otherwise.
pub fn letter_strip<A: Clone>(
    frame: &mut Frame,
    s: &mut Surface<A>,
    at: Rect,
    present: &[bool; STRIP_BUCKETS],
    jump: impl Fn(usize) -> A,
) {
    let step: u16 = if at.width >= (STRIP_BUCKETS * 2 - 1) as u16 { 2 } else { 1 };
    for bucket in 0..STRIP_BUCKETS {
        let x = at.x + bucket as u16 * step;
        if x >= at.right() {
            break;
        }
        let cell = Rect { x, y: at.y, width: 1, height: 1 };
        let hover = s.hovers(cell);
        let style = match (present[bucket], hover) {
            (_, true) => Style::default().fg(th().bright).add_modifier(Modifier::BOLD),
            (true, false) => Style::default().fg(th().text),
            (false, false) => dim(),
        };
        frame.render_widget(Paragraph::new(Span::styled(bucket_glyph(bucket).to_string(), style)), cell);
        if let Some(target) = snap_bucket(present, bucket) {
            s.click(cell, jump(target));
            // The dwell reads one rect; 27 formatted tips a frame said
            // nothing the one under the pointer does not.
            if hover {
                s.tip(cell, rust_i18n::t!("gui.lib.jump_tip", letter = bucket_glyph(target)).to_string());
            }
        }
    }
}

// ── Tooltips ─────────────────────────────────────────────────────────────────

/// Greedy word wrap at `width` cells — the rooms' sentences, one algorithm.
pub fn wrap_words(text: &str, width: usize) -> Vec<String> {
    wrap_at(text, width, false)
}

/// Greedy word wrap for tooltip copy, at [`TIP_WRAP`] cells. A word wider
/// than the box (a file path, a Japanese or Chinese sentence, which has no
/// blanks to break at) hard-breaks between graphemes — the greedy wrap
/// would emit it as one line wider than the box, which clips.
pub fn wrap_tip(text: &str) -> Vec<String> {
    wrap_at(text, TIP_WRAP, true)
}

/// [`wrap_words`] for a sentence that must show whole in `width` cells —
/// a warning, a failure — whatever its language: a word wider than the
/// room hard-breaks between graphemes, as a tooltip's does.
pub fn wrap_whole(text: &str, width: usize) -> Vec<String> {
    wrap_at(text, width, true)
}

/// What leads a warning, a line in the gold: every one, in either face
/// (the 2026-12-01 ruling). The code puts it on as it draws; the languages'
/// words, what is stored and a cut line's tooltip never have it.
pub const WARN: &str = "! ";

/// The cells [`WARN`] takes from the words' room.
pub const WARN_W: usize = 2;

/// A warning's words on one row, behind [`WARN`]; none where there are
/// none, for a form draws its error whether it has one or not. Cut after
/// this, never before: the mark is the line's.
pub fn warned(words: &str) -> String {
    if words.is_empty() { String::new() } else { format!("{WARN}{words}") }
}

/// A warning's rows, wrapped (and capped) by its caller to [`WARN_W`] less
/// than the room: the first behind [`WARN`], the others in under its words.
pub fn hung(rows: Vec<String>) -> Vec<String> {
    let lead = |(i, row): (usize, String)| if i == 0 { warned(&row) } else { " ".repeat(WARN_W) + &row };
    rows.into_iter().enumerate().map(lead).collect()
}

/// A warning wrapped whole to `room` cells ([`wrap_whole`]), its mark among
/// them; no rows where it has no words. They are lines ready to draw: a
/// paragraph that trims would take the blanks of those after the first.
pub fn warned_rows(words: &str, room: usize) -> Vec<String> {
    hung(wrap_whole(words, room.saturating_sub(WARN_W).max(1)))
}

fn wrap_at(text: &str, width: usize, hard_break: bool) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if hard_break && self::width(word) > width {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            // By cells, as the budget is: counting characters let a CJK
            // line run to twice the box; a wide character that would
            // straddle its edge starts the next line.
            let mut cells = 0;
            for grapheme in word.graphemes(true) {
                let w = grapheme_cells(grapheme);
                if cells + w > width && !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    cells = 0;
                }
                line.push_str(grapheme);
                cells += w;
            }
            continue;
        }
        // Measured in cells, as the budget is: counting characters let a
        // Japanese line run to twice the width it was given.
        let need = if line.is_empty() { self::width(word) } else { self::width(&line) + 1 + self::width(word) };
        if need > width && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Where a w×h tooltip goes for a tip TARGET: anchored to the target's
/// rect — centered under it, above it when below would leave `area`,
/// pulled inside at the edges — so the box holds ONE spot however the
/// pointer moves within the target (and never redraws while it rests).
pub fn tooltip_rect(area: Rect, target: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    let mut x = (target.x + target.width / 2).saturating_sub(w / 2);
    let mut y = target.bottom();
    if y + h > area.bottom() {
        y = target.y.saturating_sub(h);
    }
    if x + w > area.right() {
        x = area.right().saturating_sub(w);
    }
    Rect { x: x.max(area.x), y: y.max(area.y), width: w, height: h }
}

/// The caret cell that points the tooltip at its target: a box-drawing
/// stem merged INTO the border — `┴` on the top border when the box
/// hangs below the target, `┬` on the bottom border when it floats
/// above — at the target's center, clamped off the corners. None when
/// the box neither sits below nor above (degenerate clamps) or is too
/// narrow to keep its corners.
pub fn caret_cell(rect: Rect, target: Rect) -> Option<(u16, u16, &'static str)> {
    if rect.width < 3 {
        return None;
    }
    let x = (target.x + target.width / 2).clamp(rect.x + 1, rect.right().saturating_sub(2));
    if rect.y >= target.bottom() {
        Some((x, rect.y, "┴"))
    } else if rect.bottom() <= target.y {
        Some((x, rect.bottom().saturating_sub(1), "┬"))
    } else {
        None
    }
}

/// A miniature of the neutral modal, anchored to its target: Clear +
/// ground repaint beneath, Rounded DIM border with a caret stem pointing
/// at the target, wrapped default-fg text. Draw LAST — over everything.
/// Returns its footprint, for a screen with pixel surfaces to register
/// (see [`Surface::overlay`]).
pub fn draw_tooltip(frame: &mut Frame, area: Rect, target: Rect, text: &str) -> Rect {
    let lines = wrap_tip(text);
    if lines.is_empty() {
        return Rect::default();
    }
    let w = lines.iter().map(|l| width(l)).max().unwrap_or(0) as u16 + 4;
    let h = lines.len() as u16 + 2;
    let rect = tooltip_rect(area, target, w, h);
    blank(frame, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(dim());
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if let Some((x, y, glyph)) = caret_cell(rect, target) {
        frame.render_widget(
            Paragraph::new(Span::styled(glyph, dim())),
            Rect { x, y, width: 1, height: 1 },
        );
    }
    let body: Vec<Line> = lines.into_iter().map(|l| Line::from(format!(" {l}"))).collect();
    frame.render_widget(Paragraph::new(body), inner);
    rect
}

// ── Text input display ───────────────────────────────────────────────────────

/// The input line with the caret at the CURSOR (mid-line edits), windowed
/// so the caret stays visible: clipped edges render the clip mark. On bare
/// conhost the fancy caret (U+258F) and ellipsis are not in the legacy
/// fonts and draw as '?' - CP437's own `│` and `»` stand in, same single
/// cell, so the windowing math is identical (found live: the rename and
/// directory-modal carets rendered as question marks).
// No field draws through this since the wizard's moved to `field_display`
// beside the admin rooms' and the GUI's; it stays as the line those draw
// while nothing is composing, which the tests hold them to.
#[cfg_attr(not(test), allow(dead_code))]
pub fn input_display(value: &str, cursor: usize, width: u16) -> String {
    input_display_blink(value, cursor, width, true)
}

/// [`input_display`] with the caret drawn or withheld — its cell stays
/// reserved either way, so the line never shifts as it blinks. A shell
/// asks [`Surface::caret`] for the phase.
#[cfg_attr(not(test), allow(dead_code))]
pub fn input_display_blink(value: &str, cursor: usize, width: u16, on: bool) -> String {
    let (caret, clip) = input_marks();
    input_display_with(value, cursor, width, if on { caret } else { ' ' }, clip)
}

/// The caret and clip marks this terminal can draw (see [`input_display`]).
fn input_marks() -> (char, char) {
    if crate::kit::theme::legacy_conhost() {
        ('│', '»')
    } else {
        ('▏', '…')
    }
}

/// [`input_display_blink`] for the focused field, with an input method's
/// uncommitted text spliced in at the cursor and the caret after it — the
/// way every editor shows a composition in place, so にほん sits in the
/// field while it is typed and becomes the value only on commit. While
/// composing the caret holds solid: the keys are landing, as after any
/// key. Also the caret's offset from the line's start, in cells, for a
/// shell that places a candidate list by it. With no composition the
/// line is exactly [`input_display_blink`]'s.
///
/// A masked field (a password) hands its value in masked already, and
/// its mark as `mask`: the composition is drawn as that mark, one per
/// character, like the value around it — never in clear beside a row of
/// bullets.
pub fn input_display_composing(
    value: &str,
    cursor: usize,
    width: u16,
    on: bool,
    composition: &str,
    mask: Option<char>,
) -> (String, u16) {
    let (caret, clip) = input_marks();
    let (line, at) = if composition.is_empty() {
        input_window(value, cursor, width, if on { caret } else { ' ' }, clip)
    } else {
        let cursor = cursor.min(value.chars().count());
        let byte = value.char_indices().nth(cursor).map_or(value.len(), |(i, _)| i);
        let composition: String = match mask {
            Some(mark) => composition.chars().map(|_| mark).collect(),
            None => composition.to_string(),
        };
        let spliced = format!("{}{composition}{}", &value[..byte], &value[byte..]);
        input_window(&spliced, cursor + composition.chars().count(), width, caret, clip)
    };
    // The cells before the caret, by the rule the line is drawn by.
    let before: String = line.chars().take(at).collect();
    (line, u16::try_from(self::width(&before)).unwrap_or(u16::MAX))
}

/// The focused field of a page that draws on a surface of its own (an
/// admin room, hosted in the GUI's Admin tab or not): the line
/// [`input_display_composing`] draws, with the surface's composition and
/// the caret held steady, and the caret's cell noted on the surface
/// ([`Surface::note_caret`]), `x` and `y` being the cell the line starts
/// in. A host lifts the note onto its own surface, which is how the GUI's
/// window knows the room's field has the keyboard and turns its paste and
/// its input method on for it, the candidate list at the caret, as it
/// does for the GUI's own fields (`gui::text_field`). Everywhere else the
/// note goes unread and the composition stays empty, so the line is the
/// one [`input_display`] draws. A masked field hands its value in masked
/// already and its mark as `mask`. The caret does not blink here: a host
/// times its frames by its own surface's blink clock, not the page's.
pub fn field_display<A: Clone>(
    ui: &mut Surface<A>,
    x: u16,
    y: u16,
    value: &str,
    cursor: usize,
    width: u16,
    mask: Option<char>,
) -> String {
    let (line, caret) = field_line(ui, value, cursor, width, mask);
    ui.note_caret(Position { x: x.saturating_add(caret), y });
    line
}

/// [`field_display`]'s line and the caret's offset in it, in cells,
/// noting nothing: for a field whose line is placed only once it has been
/// measured (a filter right-aligned with what follows it), which notes
/// its caret itself when it knows where the line starts.
pub fn field_line<A: Clone>(
    ui: &Surface<A>,
    value: &str,
    cursor: usize,
    width: u16,
    mask: Option<char>,
) -> (String, u16) {
    input_display_composing(value, cursor, width, true, ui.composition(), mask)
}

/// Pure core - unit-tested with explicit marks so the assertions hold on
/// every OS and terminal the tests run under.
#[cfg(test)]
fn input_display_with_fancy(value: &str, cursor: usize, width: u16) -> String {
    input_display_with(value, cursor, width, '▏', '…')
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn input_display_with(value: &str, cursor: usize, width: u16, caret: char, clip: char) -> String {
    input_window(value, cursor, width, caret, clip).0
}

/// The windowed line, and the caret's index in it, in characters. The
/// clip marks never land on the caret: a window that starts past the
/// value's start keeps the caret at least one in, and one that stops short
/// of its end keeps it at least one short.
///
/// The window is measured in cells, not characters: `width` is the cells
/// the field has, and a wide character (kana, hanzi, hangul) takes two of
/// them. Counting characters let a line of CJK run to twice the field's
/// width, past its border, and put the caret's cell outside the field.
/// That was wrong in a terminal as much as in the GUI's window, so this is
/// a correctness fix both share; for text of narrow characters only, the
/// window is what it always was. A wide character that does not fit
/// beside a clip mark is left out whole, so a line may come up a cell
/// short of `width`, never over it.
///
/// And it walks graphemes, not characters, each at its [`grapheme_cells`]:
/// the clusters ratatui fills its cells by, so a cluster shows whole or not
/// at all and the line's cells are the cells drawn. Walking characters, the
/// characters that extend a grapheme (a flag's tags, a combining mark,
/// VS16, a ZWJ) took no cells: the walk back took them for free and stopped
/// on their base when it did not fit, so the line began with the tail of a
/// cluster whose base was cut (ratatui hangs it on the clip mark's cell,
/// which the window drew as a box), ❤️ counted a cell short and ran past
/// the field, and a ZWJ family counted six cells for its two. The caret is
/// a character of its own in the line it is cut from; a caret inside a
/// cluster (the cursor counts characters, so Left steps into a flag's tags)
/// splits it there, and the window keeps the caret's own cluster.
fn input_window(
    value: &str,
    cursor: usize,
    width: u16,
    caret: char,
    clip: char,
) -> (String, usize) {
    use unicode_segmentation::UnicodeSegmentation;
    let w = width as usize;
    if w < 3 {
        return (clip.to_string(), 0);
    }
    let mut chars: Vec<char> = value.chars().collect();
    let cursor = cursor.min(chars.len());
    chars.insert(cursor, caret);
    let line: String = chars.iter().collect();
    // Each cluster's first character, and the cells before it (a prefix
    // sum, so a run's cells are one subtraction): `starts[i]..starts[i + 1]`
    // are cluster i's characters, `before[j] - before[i]` the cells of
    // clusters i..j.
    let mut starts = vec![0];
    let mut before = vec![0];
    for grapheme in line.graphemes(true) {
        starts.push(starts[starts.len() - 1] + grapheme.chars().count());
        before.push(before[before.len() - 1] + grapheme_cells(grapheme));
    }
    let n = starts.len() - 1;
    let cells = |from: usize, to: usize| before[to] - before[from];
    if cells(0, n) <= w {
        return (line, cursor);
    }
    // The caret's cluster: the caret itself, or a cluster it begins (a
    // combining mark after it hangs on it).
    let at = starts.iter().rposition(|&s| s <= cursor).unwrap_or(0).min(n - 1);
    // The window is clusters start..end between the clip marks it needs: one
    // before when it starts past the value's start, one after when it
    // stops short of its end.
    let fits = |start: usize, end: usize| {
        cells(start, end) + usize::from(start > 0) + usize::from(end < n) <= w
    };
    // The caret is the window's last cluster before the trailing clip —
    // unless what follows it would take no more than the clip's own cell,
    // when it shows instead — and the window reaches back from there as
    // far as fits. One that reaches the value's start has room left after
    // the caret, which the text after it takes.
    let mut end = at + 1;
    if cells(end, n) <= 1 {
        end = n;
    }
    let mut start = end;
    while start > 0 && fits(start - 1, end) {
        start -= 1;
    }
    while start == 0 && end < n && fits(0, end + 1) {
        end += 1;
    }
    let (from, to) = (starts[start], starts[end]);
    let mut out = String::new();
    if start > 0 {
        out.push(clip);
    }
    out.extend(&chars[from..to]);
    if end < n {
        out.push(clip);
    }
    (out, cursor - from + usize::from(start > 0))
}

// ── The pointer contract (OSC 22) ────────────────────────────────────────────

/// The OSC 22 payload for a pointer state — both name families, X cursor
/// names first and CSS names last, so every dialect lands on the same
/// shape: xterm (where OSC 22 originates) resolves the X/theme names,
/// while kitty, Ghostty and foot speak the kitty spec's CSS names.
/// Unknown names are ignored, so the pair is harmless everywhere else.
/// Probed 2026-08: NEITHER macOS terminal implements OSC 22 — Apple
/// Terminal (470.2) and iTerm2 (3.6.11) both keep their I-beam; their
/// pointers cannot be changed by any escape.
pub fn pointer_shape_seq(hand: bool) -> &'static str {
    if hand {
        "\x1b]22;hand2\x1b\\\x1b]22;pointer\x1b\\"
    } else {
        "\x1b]22;left_ptr\x1b\\\x1b]22;default\x1b\\"
    }
}

/// Empty name = hand the pointer back to the terminal's own behavior —
/// the shell underneath wants its text beam again, not our arrow.
pub const POINTER_RESET: &str = "\x1b]22;\x1b\\";

/// Set the pointer over the surface: the default arrow everywhere, a hand
/// over clickables. Announce once at startup (terminals keep their text
/// beam until an app says otherwise), then emit only on state CHANGES
/// so the stream is not littered with it.
pub fn set_pointer_shape(hand: bool, mouse_on: bool) {
    if !mouse_on {
        return;
    }
    let _ = execute!(std::io::stdout(), ratatui::crossterm::style::Print(pointer_shape_seq(hand)));
}

/// Restores the terminal's original default background (the exact value
/// the OSC 11 query captured) on drop — including the unwind path, where
/// ratatui's panic hook restores everything except the background claim.
pub struct GroundGuard;
impl Drop for GroundGuard {
    fn drop(&mut self) {
        if let Some(seq) = theme::release_ground() {
            let _ = execute!(std::io::stdout(), ratatui::crossterm::style::Print(seq));
        }
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_footprints_are_the_next_frames_cover_to_draw_under() {
        let mut s: Surface<u8> = Surface::new();
        s.begin_frame();
        s.overlay(Rect { x: 0, y: 0, width: 10, height: 10 });
        let inside = Rect { x: 2, y: 2, width: 3, height: 3 };
        let outside = Rect { x: 20, y: 20, width: 3, height: 3 };
        assert!(!s.covered_last_frame(inside), "this frame's overlays draw after the base layer");
        s.begin_frame();
        assert!(s.covered_last_frame(inside), "last frame's footprint stands for one frame");
        assert!(!s.covered_last_frame(outside));
        s.clear_registries();
        assert!(s.covered_last_frame(inside), "the modal-inertness clear keeps the footprints");
        s.begin_frame();
        assert!(!s.covered_last_frame(inside), "and the frame after it leaves is clear");
    }

    /// The footprints moving is what a shell watches to bring the next
    /// frame forward: the frame an overlay opens on, the frame it closes on
    /// and the frame it moves on, never a frame that repeats the last.
    #[test]
    fn the_overlays_moving_is_told_on_the_frame_they_move() {
        let mut s: Surface<u8> = Surface::new();
        let modal = Rect { x: 0, y: 0, width: 10, height: 10 };
        s.begin_frame();
        assert!(!s.overlays_moved(), "nothing then nothing");
        s.overlay(modal);
        assert!(s.overlays_moved(), "the frame a modal opens on");
        s.begin_frame();
        s.overlay(modal);
        assert!(!s.overlays_moved(), "the same modal again is still");
        s.begin_frame();
        s.overlay(Rect { x: 1, ..modal });
        assert!(s.overlays_moved(), "a moved one");
        s.begin_frame();
        assert!(s.overlays_moved(), "the frame it closes on");
        s.begin_frame();
        assert!(!s.overlays_moved());
    }

    /// A watcher hears every overlay as it registers, in order, the modal
    /// frame's among them, and changes nothing the surface itself answers.
    #[test]
    fn an_overlay_watcher_is_told_each_footprint_as_it_registers() {
        use std::sync::{Arc, Mutex};
        let heard = Arc::new(Mutex::new(Vec::new()));
        let mut s: Surface<u8> = Surface::new();
        let ear = heard.clone();
        s.watch_overlays(move |rect| ear.lock().unwrap().push(rect));
        let tip = Rect { x: 1, y: 1, width: 4, height: 1 };
        s.begin_frame();
        let backend = ratatui::backend::TestBackend::new(40, 12);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                modal_frame_on(frame, &mut s, frame.area(), 20, 6, Color::White);
            })
            .unwrap();
        s.overlay(tip);
        let modal = modal_rect(Rect::new(0, 0, 40, 12), 20, 6, 6);
        assert_eq!(*heard.lock().unwrap(), [modal, tip]);
        s.begin_frame();
        assert!(s.covered_last_frame(modal) && s.covered_last_frame(tip));
    }

    #[test]
    fn pointer_shapes_speak_both_name_families_and_reset_is_empty() {
        assert_eq!(pointer_shape_seq(true), "\x1b]22;hand2\x1b\\\x1b]22;pointer\x1b\\");
        assert_eq!(pointer_shape_seq(false), "\x1b]22;left_ptr\x1b\\\x1b]22;default\x1b\\");
        assert_eq!(POINTER_RESET, "\x1b]22;\x1b\\");
    }

    #[test]
    fn tooltips_wrap_at_the_cap_and_never_split_words() {
        assert_eq!(wrap_tip("Remove this folder"), vec!["Remove this folder"]);
        let two = wrap_tip("This folder's name in mStream — click to rename");
        assert_eq!(two.len(), 2);
        assert!(two.iter().all(|l| l.chars().count() <= TIP_WRAP));
        assert_eq!(two.join(" "), "This folder's name in mStream — click to rename");
        assert!(wrap_tip("   ").is_empty());
    }

    #[test]
    fn sentences_wrap_by_cells_so_a_wide_script_keeps_inside_its_budget() {
        let text = "最初のユーザーがログインを有効にします — ウェブアプリ、アプリ、そしてこのプレイヤーで。";
        let lines = wrap_words(text, 79);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines.iter().all(|l| width(l) <= 79), "{lines:?}");
        assert_eq!(lines.join(" "), text);
        assert_eq!(wrap_words("one two three", 7), vec!["one two", "three"], "a Latin line is as it was");
    }

    /// A form draws its error every frame, empty as a rule: a mark before no
    /// words would stand under a field that is fine.
    #[test]
    fn a_warning_with_no_words_has_no_mark() {
        assert_eq!(warned(""), "");
        assert!(hung(Vec::new()).is_empty() && warned_rows("", 40).is_empty() && warned_rows(" ", 40).is_empty());
        assert_eq!(warned("no answer"), "! no answer");
    }

    /// The first row alone has the mark, the others stand under the words,
    /// none past the room and nothing lost. A second mark would read as a
    /// second warning. Japanese and Chinese have no blanks to break at, so a
    /// wrap by words left them on one row, cut at the room's end.
    #[test]
    fn a_warning_is_led_once_and_hangs_under_its_words_in_every_language() {
        assert_eq!(warned_rows("the server did not answer", 12), ["! the server", "  did not", "  answer"]);
        let packed = |text: &str| text.split_whitespace().collect::<String>();
        for code in ["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"] {
            let words = rust_i18n::t!("gui.discover.turned_off", locale = code).repeat(4);
            for room in [20, 47, 79] {
                let rows = warned_rows(&words, room);
                assert!(rows.len() > 1 && rows.iter().all(|row| width(row) <= room), "{code} at {room}: {rows:?}");
                assert!(rows[0].starts_with(WARN) && !rows[0].starts_with("!  "), "{code} at {room}: {rows:?}");
                assert!(rows[1..].iter().all(|row| row.starts_with("  ") && !row.starts_with("   ")), "{code} at {room}: {rows:?}");
                let said: String = rows.iter().map(|row| &row[WARN_W..]).collect();
                assert_eq!(packed(&said), packed(&words), "{code} at {room}: nothing lost");
            }
        }
    }

    #[test]
    fn a_tooltip_breaks_a_sentence_with_no_blanks_by_cells_and_its_box_fits_them() {
        // Japanese has no blanks to break at: the sentence hard-breaks
        // between characters at 40 cells — 20 of them, not 40.
        let sentence = "は各曲のタグから決まるため、これらの曲は複数のフォルダーに入ることがあります。";
        let lines = wrap_tip(&format!("‹アーティスト› {sentence}"));
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!((lines[0].as_str(), width(&lines[1])), ("‹アーティスト›", TIP_WRAP));
        assert_eq!(lines[1..].concat(), sentence);
        // A wide character never straddles the edge: one cell short, it goes down.
        let odd = wrap_tip(&format!("a{}", "曲".repeat(25)));
        assert_eq!((odd[0].as_str(), odd[1].as_str()), (format!("a{}", "曲".repeat(19)).as_str(), "曲曲曲曲曲曲"));
        // A path is as it was.
        let path = "x".repeat(50);
        assert_eq!(wrap_tip(&path), vec!["x".repeat(40), "x".repeat(10)]);
        // The box is the widest line's cells, the border and a blank each side.
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 20)).unwrap();
        let mut rect = Rect::default();
        terminal
            .draw(|f| rect = draw_tooltip(f, f.area(), Rect { x: 40, y: 2, width: 10, height: 1 }, &format!("‹アーティスト› {sentence}")))
            .unwrap();
        assert_eq!((rect.width, rect.height), (TIP_WRAP as u16 + 4, 5));
    }

    #[test]
    fn tooltips_anchor_to_the_target_and_flip_inside_the_frame() {
        let area = Rect { x: 0, y: 0, width: 100, height: 40 };
        let mid = Rect { x: 40, y: 10, width: 14, height: 3 };
        let r = tooltip_rect(area, mid, 24, 3);
        assert_eq!((r.x, r.y), (35, 13));
        let bar = Rect { x: 84, y: 37, width: 14, height: 3 };
        let r = tooltip_rect(area, bar, 22, 3);
        assert_eq!(r.y, 34);
        assert!(r.right() <= 100);
        let x_ctl = Rect { x: 88, y: 12, width: 3, height: 1 };
        let r = tooltip_rect(area, x_ctl, 22, 3);
        assert!(r.right() <= 100 && r.bottom() <= 40);
        assert_eq!(r.y, 13);
        let r = tooltip_rect(area, mid, 200, 3);
        assert_eq!(r.width, 100);
    }

    #[test]
    fn the_caret_stem_points_at_the_target_center_from_the_connecting_edge() {
        let area = Rect { x: 0, y: 0, width: 100, height: 40 };
        let mid = Rect { x: 40, y: 10, width: 14, height: 3 };
        let r = tooltip_rect(area, mid, 24, 3);
        assert_eq!(caret_cell(r, mid), Some((47, r.y, "┴")));
        let bar = Rect { x: 84, y: 37, width: 14, height: 3 };
        let r = tooltip_rect(area, bar, 22, 3);
        assert_eq!(caret_cell(r, bar), Some((91, r.bottom() - 1, "┬")));
        let edge = Rect { x: 97, y: 10, width: 3, height: 1 };
        let r = tooltip_rect(area, edge, 22, 3);
        let (x, _, _) = caret_cell(r, edge).unwrap();
        assert!(x > r.x && x < r.right() - 1);
        assert_eq!(caret_cell(Rect { x: 0, y: 5, width: 2, height: 3 }, mid), None);
    }

    #[test]
    fn bar_jump_maps_the_track_proportionally_and_clamps_the_ends() {
        let bar = Rect { x: 79, y: 10, width: 1, height: 6 };
        assert_eq!(bar_jump(bar, 9, 11), 0, "top of the track");
        assert_eq!(bar_jump(bar, 9, 14), 9, "bottom of the track");
        assert_eq!(bar_jump(bar, 9, 12), 3, "proportional in between");
        assert_eq!(bar_jump(bar, 9, 10), 0, "endcap rows clamp to the ends");
        assert_eq!(bar_jump(bar, 9, 40), 9, "past the bar clamps too");
        let tiny = Rect { x: 79, y: 10, width: 1, height: 3 };
        assert_eq!(bar_jump(tiny, 4, 11), 2);
    }

    #[test]
    fn the_table_view_scrolls_freely_but_follows_a_reveal() {
        assert_eq!(table_view(3, None, 9, 10), (0, 3));
        assert_eq!(table_view(20, None, 5, 8), (5, 8));
        assert_eq!(table_view(20, None, 99, 8), (12, 8));
        assert_eq!(table_view(20, Some(15), 0, 8), (8, 8));
        assert_eq!(table_view(20, Some(2), 10, 8), (2, 8));
        assert_eq!(table_view(20, Some(6), 5, 8), (5, 8));
        assert_eq!(table_view(0, None, 0, 8), (0, 0));
        assert_eq!(table_view(5, None, 0, 0), (0, 0));
    }

    #[test]
    fn the_list_view_shows_its_cursor_only_while_the_keyboard_holds_it() {
        // The list-cursor law: stowed at rest, so the row is painted only
        // after a walking key; the reveal comes with the pick-up and is
        // spent by the next frame; a stow leaves the cursor unpainted but
        // does not move it.
        let mut view = ListView::default();
        assert_eq!(view.shown(Some(3)), None, "nothing lit at rest");
        view.pick_up();
        assert_eq!(view.shown(Some(3)), Some(3), "picked up, the row paints");
        assert!(view.reveal, "and the frame brings it into view");
        assert_eq!(view.window(20, Some(15), 8), (8, 8), "the reveal yanks the window");
        assert!(!view.reveal, "once");
        view.stow();
        assert_eq!(view.shown(Some(3)), None, "stowed, nothing lit");
        assert_eq!(view.window(20, Some(3), 8), (8, 8), "and the window stays where it was");
    }

    #[test]
    fn a_long_input_windows_around_the_cursor() {
        assert_eq!(input_display_with_fancy("short", 5, 20), "short▏");
        let long = "/very/long/path/that/does/not/fit/anywhere/music";
        let shown = input_display_with_fancy(long, long.chars().count(), 20);
        assert_eq!(shown.chars().count(), 20);
        assert!(shown.starts_with('…') && shown.ends_with("music▏"));
        let shown = input_display_with_fancy(long, 0, 20);
        assert!(shown.starts_with("▏/very") && shown.ends_with('…'));
        let shown = input_display_with_fancy(long, 24, 20);
        assert_eq!(shown.chars().count(), 20);
        assert!(shown.starts_with('…') && shown.ends_with('…') && shown.contains('▏'));
        assert_eq!(input_display_with_fancy("123456789", 4, 10), "1234▏56789");
    }

    /// The window counts cells: wide text fits the field it is drawn in,
    /// in a terminal and in the window alike, and the caret's cell the
    /// composing line reports stays inside it. Counting characters, ten
    /// kana in a ten-cell field drew twenty cells and put the caret at 20.
    #[test]
    fn wide_text_windows_by_cells_and_keeps_the_caret_in_the_field() {
        let w = |line: &str| width(line);
        let kana = "あいうえおかきくけこ";
        // At the end: the clip, as many kana as fit, the caret.
        assert_eq!(input_display_with_fancy(kana, 10, 10), "…きくけこ▏");
        // At the start: the caret, the kana that fit, the clip.
        assert_eq!(input_display_with_fancy(kana, 0, 10), "▏あいうえ…");
        // Mid-value: the caret one short of the trailing clip. A fourth
        // kana before it would make eleven cells, so the line is nine.
        assert_eq!(input_display_with_fancy(kana, 6, 10), "…えおか▏…");
        // Narrow and wide together, cursor anywhere: never past the field.
        let mixed = "ab日本cd語ef한국gh";
        for width in 3..20u16 {
            for cursor in 0..=mixed.chars().count() {
                let shown = input_display_with_fancy(mixed, cursor, width);
                assert!(w(&shown) <= width as usize, "{shown:?} at {cursor} in {width}");
                assert!(shown.contains('▏'), "the caret always shows: {shown:?}");
            }
        }
        // A composition of kana: the caret's reported cell is in the field.
        for width in [6u16, 10, 15] {
            let (line, at) = input_display_composing("東京", 2, width, true, "にほんご", None);
            assert!(w(&line) <= width as usize, "{line:?} in {width}");
            assert!(at < width, "the caret's cell {at} is past a {width}-cell field: {line:?}");
            assert!(line.ends_with('▏'), "the caret follows the composition: {line:?}");
        }
    }

    /// A field never shows part of a cluster at its clipped ends. England's flag is 🏴 and six
    /// tag characters that take no cells; with the caret at the end of a value that scrolls,
    /// the line's left clip fell between 🏴 (two cells, which did not fit) and its tags (free),
    /// so the line began `…` and the tags, which ratatui hangs on the clip's cell and the
    /// window drew as a box. Every line, at every caret between clusters and every width, is
    /// whole clusters of the value between its marks.
    #[test]
    fn a_clipped_field_shows_a_cluster_whole_or_not_at_all() {
        use unicode_segmentation::UnicodeSegmentation;
        let england = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}";
        // The reported case: the base does not fit beside the clip, the tags would.
        let value = format!("aaaa{england}bbbbbbbbbb");
        let end = value.chars().count();
        assert_eq!(input_display_with_fancy(&value, end, 13), "…bbbbbbbbbb▏");
        assert_eq!(input_display_with_fancy(&value, end, 14), format!("…{england}bbbbbbbbbb▏"));
        // And at the other end, the window reaching right from the value's start: a ZWJ
        // family whose man fits and whose woman does not was cut after the joiner. It is
        // one cluster of two cells, ratatui's width for it: left out whole where those two
        // cells and the clip do not fit, shown whole where they do (counted per character,
        // its six cells kept it out of a line with room for it).
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(input_display_with_fancy(&format!("aa{family}bb"), 0, 5), "▏aa…");
        let shown = input_display_with_fancy(&format!("aa{family}bb"), 0, 6);
        assert_eq!(shown, format!("▏aa{family}…"));
        let w = |line: &str| width(line);
        let clusters = [
            england,
            "e\u{301}",
            "\u{2764}\u{FE0F}",
            "\u{1F1FA}\u{1F1F8}",
            family,
            "\u{1F44D}\u{1F3FD}",
        ];
        for cluster in clusters {
            let value = format!("ab{cluster}cd{cluster}ef");
            let mut bounds = vec![0];
            for grapheme in value.graphemes(true) {
                bounds.push(bounds[bounds.len() - 1] + grapheme.chars().count());
            }
            let chars: Vec<char> = value.chars().collect();
            for &cursor in &bounds {
                for width in 3..24u16 {
                    let shown = input_display_with_fancy(&value, cursor, width);
                    assert!(w(&shown) <= width as usize, "{shown:?} at {cursor} in {width}");
                    let text: String = shown.chars().filter(|&c| c != '▏' && c != '…').collect();
                    let shown_chars = text.chars().count();
                    let found = (0..=chars.len() - shown_chars).find(|&from| {
                        chars[from..from + shown_chars].iter().copied().eq(text.chars())
                            && bounds.contains(&from)
                            && bounds.contains(&(from + shown_chars))
                    });
                    assert!(found.is_some(), "{shown:?} at {cursor} in {width} cuts a cluster");
                }
            }
        }
    }

    /// The clusters the width rule is held to ratatui on: an emoji with VS16, a keycap, a flag of
    /// regional indicators, a subdivision flag of tags, a ZWJ family, a skin tone, hangul, kana,
    /// a hanzi, a decomposed é, a plain word, and a mixed string of them.
    const PARITY: [&str; 12] = [
        "\u{2764}\u{FE0F}",
        "1\u{FE0F}\u{20E3}",
        "\u{1F1FA}\u{1F1F8}",
        "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        "\u{1F44D}\u{1F3FD}",
        "\u{D55C}",
        "\u{304B}",
        "\u{65E5}",
        "e\u{301}",
        "music",
        concat!(
            "a\u{2764}\u{FE0F}b1\u{FE0F}\u{20E3}\u{1F1FA}\u{1F1F8}c",
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{1F44D}\u{1F3FD}",
            "\u{D55C}\u{304B}\u{65E5}e\u{301}",
        ),
    ];

    /// The cells ratatui fills setting `text` into a buffer wide enough for it: the cursor's
    /// advance, which counts each grapheme's cell and the cells its width hides.
    fn ratatui_cells(text: &str) -> usize {
        let mut buffer = ratatui::buffer::Buffer::empty(Rect::new(0, 0, 200, 1));
        let (x, _) = buffer.set_stringn(0, 0, text, usize::MAX, Style::default());
        x as usize
    }

    /// The row `line` leaves in a 40-cell `TestBackend` filled with `#`, set from column 0
    /// the way the GUI's `put` sets it: with the buffer's edge as its only budget.
    fn drawn_over_sentinels(line: &str) -> Vec<String> {
        use ratatui::{Terminal, backend::TestBackend};
        let mut terminal = Terminal::new(TestBackend::new(40, 1)).unwrap();
        terminal
            .draw(|frame| {
                let buffer = frame.buffer_mut();
                for x in 0..40 {
                    buffer[(x, 0)].set_symbol("#");
                }
                buffer.set_stringn(0, 0, line, usize::MAX, Style::default());
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..40).map(|x| buffer[(x, 0)].symbol().to_string()).collect()
    }

    /// One width rule, ratatui's: the kit measures every cluster at the cells ratatui fills
    /// with it. Summing per character, ❤️ and 1️⃣ were a cell short (their VS16 widens them),
    /// a ZWJ family four cells over and a skin tone two.
    #[test]
    fn the_width_rule_is_the_cells_ratatui_draws() {
        use unicode_width::UnicodeWidthChar;
        let per_char = |text: &str| text.chars().filter_map(UnicodeWidthChar::width).sum::<usize>();
        for text in PARITY {
            assert_eq!(width(text), ratatui_cells(text), "{text:?}: the kit's against ratatui's");
            let graphemes: usize = unicode_segmentation::UnicodeSegmentation::graphemes(text, true)
                .map(grapheme_cells)
                .sum();
            assert_eq!(graphemes, width(text), "{text:?}: grapheme by grapheme");
            eprintln!("{text:?}: {} cells, {} summed per character", width(text), per_char(text));
        }
        for cluster in &PARITY[..10] {
            assert!(width(cluster) <= 2, "{cluster:?} is one cluster of at most two cells");
        }
        // The controls ratatui drops, and a mark with no base, take no cells.
        for text in ["a\tb", "a\r\nb", "\u{301}a", "a\u{7}"] {
            assert_eq!(width(text), ratatui_cells(text), "{text:?}");
        }
        // Halfwidth katakana's sound mark: its own cell, as ratatui counts it.
        assert_eq!(width("\u{FF76}\u{FF9E}"), ratatui_cells("\u{FF76}\u{FF9E}"));
    }

    /// A field N cells wide never writes past its Nth cell, whatever clusters it holds and
    /// wherever its caret: the cell after it keeps the `#` it had. And the caret's reported
    /// cell is where ratatui draws the caret.
    #[test]
    fn a_field_of_any_cluster_stays_inside_its_cells() {
        use unicode_segmentation::UnicodeSegmentation;
        for cluster in PARITY {
            let values = [cluster.repeat(9), format!("ab{cluster}cd{cluster}ef{cluster}gh")];
            for value in values {
                let mut bounds = vec![0];
                for grapheme in value.graphemes(true) {
                    bounds.push(bounds[bounds.len() - 1] + grapheme.chars().count());
                }
                for &cursor in &bounds {
                    for n in 3..30u16 {
                        let (line, at) = input_display_composing(&value, cursor, n, true, "", None);
                        let row = drawn_over_sentinels(&line);
                        assert_eq!(width(&line), ratatui_cells(&line), "{line:?}");
                        assert!(width(&line) <= n as usize, "{line:?} at {cursor} over {n} cells");
                        for (x, cell) in row.iter().enumerate().skip(n as usize) {
                            assert_eq!(cell, "#", "{line:?} at {cursor} in {n} wrote cell {x}");
                        }
                        let caret = (0..40).find(|&x| row[x].contains(input_marks().0));
                        assert_eq!(caret, Some(at as usize), "{line:?}: the caret's cell");
                    }
                }
            }
        }
    }

    #[test]
    fn the_caret_withheld_leaves_its_cell_so_the_line_never_shifts() {
        assert_eq!(input_display_blink("1234", 2, 10, false), "12 34");
        assert_eq!(input_display_blink("1234", 2, 10, true).chars().count(), 5);
        let long = "/very/long/path/that/does/not/fit/anywhere/music";
        let on = input_display_blink(long, 24, 20, true);
        let off = input_display_blink(long, 24, 20, false);
        assert_eq!((on.chars().count(), off.chars().count()), (20, 20));
        let differ: Vec<usize> =
            on.chars().zip(off.chars()).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect();
        assert_eq!(differ.len(), 1, "one cell blinks, the rest stand: {on} / {off}");
        assert_eq!(off.chars().nth(differ[0]), Some(' '));
    }

    #[test]
    fn a_composition_splices_in_at_the_cursor_with_the_caret_after_it() {
        // No composition: the very line the blinking caret draws, either
        // phase, and the caret's cell after the text before it.
        for on in [true, false] {
            let (line, at) = input_display_composing("abcd", 2, 20, on, "", None);
            assert_eq!(line, input_display_blink("abcd", 2, 20, on));
            assert_eq!(at, 2);
        }
        // Composing at the end, mid-value and at the start: the text goes
        // in at the cursor and the caret follows it, solid even in the
        // blink's off phase. Kana are two cells each.
        let caret = input_display_blink("", 0, 5, true);
        let shown = input_display_composing("", 0, 20, false, "にほん", None);
        assert_eq!(shown, (format!("にほん{caret}"), 6));
        let shown = input_display_composing("ab", 1, 20, true, "x", None);
        assert_eq!(shown, (format!("ax{caret}b"), 2));
        let shown = input_display_composing("ab", 0, 20, false, "日", None);
        assert_eq!(shown, (format!("日{caret}ab"), 2));
        // The value itself is not touched; a cursor past the end is the
        // end; a long composition windows around the caret like any text.
        assert_eq!(input_display_composing("ab", 9, 20, true, "c", None).0, format!("abc{caret}"));
        let (line, at) = input_display_composing("0123456789", 10, 8, true, "abcdef", None);
        assert_eq!(line.chars().count(), 8);
        assert!(line.ends_with(&format!("cdef{caret}")), "{line}");
        assert_eq!(at, 7);
    }

    /// A masked field's composition is drawn as its mark, one per
    /// character: nothing an input method composes for a password shows in
    /// clear. The value comes in masked already, as the field draws it.
    #[test]
    fn a_masked_fields_composition_is_drawn_masked() {
        let caret = input_display_blink("", 0, 5, true);
        let (line, at) = input_display_composing("••", 2, 20, true, "にほ", Some('•'));
        assert_eq!((line.as_str(), at), (format!("••••{caret}").as_str(), 4));
        assert!(!line.contains('に') && !line.contains('ほ'), "{line}");
        // Mid-value too, and an unmasked field is untouched.
        let (line, _) = input_display_composing("•••", 1, 20, false, "pw", Some('•'));
        assert_eq!(line, format!("•••{caret}••"));
        let plain = input_display_composing("ab", 2, 20, true, "pw", None).0;
        assert_eq!(plain, format!("abpw{caret}"));
    }

    #[test]
    fn the_surface_keeps_the_caret_cell_for_a_frame_and_the_composition_until_told() {
        let mut s: Surface<i32> = Surface::new();
        assert_eq!((s.caret_at(), s.composition()), (None, ""));
        s.note_caret(Position { x: 7, y: 3 });
        s.set_composition("にほ");
        assert_eq!(s.caret_at(), Some(Position { x: 7, y: 3 }));
        s.begin_frame();
        assert_eq!(s.caret_at(), None, "a frame that draws no field has no caret");
        assert_eq!(s.composition(), "にほ", "the input method's text outlives frames");
        s.set_composition("");
        assert_eq!(s.composition(), "");
    }

    /// The caret's count moves with everything that sets or clears its
    /// cell: a field's note, a modal laid over it, the registries dropped,
    /// a frame begun; a note of the same cell again too. The blink's ask, a
    /// touch and a composition leave it, as they leave the cell. Past its
    /// top it wraps. A host that noted the GUI's open filter before a modal
    /// drew over it, and noted it again after egui's pass on a count that
    /// did not move with the modal, would turn the input method back on
    /// under the modal and read a paste into a field without the keys.
    #[test]
    fn the_surfaces_caret_count_moves_with_every_note_and_every_modal() {
        let mut s: Surface<i32> = Surface::new();
        let at = Position { x: 7, y: 3 };
        let moved = |s: &mut Surface<i32>, what: &str, touch: &dyn Fn(&mut Surface<i32>)| {
            let before = s.caret_seq();
            touch(s);
            assert_eq!(s.caret_seq(), before.wrapping_add(1), "{what}");
        };
        moved(&mut s, "a note", &|s| s.note_caret(at));
        moved(&mut s, "the same note again", &|s| s.note_caret(at));
        moved(&mut s, "a modal laid over it", &|s| s.modal_over());
        moved(&mut s, "a modal with no caret under it", &|s| s.modal_over());
        moved(&mut s, "the registries dropped", &|s| s.clear_registries());
        moved(&mut s, "a frame begun", &|s| s.begin_frame());
        let still = s.caret_seq();
        s.caret();
        s.caret_touch();
        s.set_composition("にほ");
        let _ = s.caret_at();
        assert_eq!(s.caret_seq(), still, "the blink, a touch and a composition move nothing");
        s.caret_seq = u32::MAX;
        moved(&mut s, "past its top", &|s| s.note_caret(at));
        assert_eq!(s.caret_seq(), 0, "it wraps");
    }

    /// The rows a field narrows are told as one patch, however many times they
    /// were noted, while a field has the keyboard; a modal laid over them and the
    /// next frame drop them, so a modal's own field narrows none of them. A list
    /// drawn in points ends inside a cell, and has none of the rest of it.
    #[test]
    fn the_rows_a_field_narrows_are_told_while_it_has_the_keyboard() {
        let mut s: Surface<i32> = Surface::new();
        let row = |y| Rect { x: 4, y, width: 20, height: 1 };
        let both = |s: &mut Surface<i32>| {
            s.note_narrowed(row(6));
            s.note_narrowed(row(7));
        };
        both(&mut s);
        assert_eq!(s.narrowed(), None, "no field has the keyboard");
        s.note_caret(Position { x: 7, y: 3 });
        assert_eq!(s.narrowed(), Some(Patch { left: 4.0, top: 6.0, right: 24.0, bottom: 8.0 }));
        s.note_narrowed(Patch { left: 5.0, top: 5.75, right: 24.5, bottom: 6.0 });
        let rows = s.narrowed().expect("all of them");
        assert!([(4.0, 5.75), (24.4, 7.9)].iter().all(|at| rows.holds(*at)), "{rows:?}");
        assert!(![(4.0, 5.7), (3.9, 6.5), (24.5, 6.5), (4.0, 8.0)].iter().any(|at| rows.holds(*at)), "{rows:?}");
        for (over, drop) in [("a modal", Surface::modal_over as fn(&mut Surface<i32>)), ("a frame", Surface::begin_frame)] {
            drop(&mut s);
            s.note_caret(Position { x: 9, y: 9 });
            assert_eq!(s.narrowed(), None, "{over}");
            both(&mut s);
        }
    }

    /// A hosted page's focused field ([`field_display`]): while nothing is
    /// composing the line is the one [`input_display`] draws, and the cell
    /// noted holds the caret wherever the window over a long value stands;
    /// a composition goes in before the caret, a masked field's as marks.
    #[test]
    fn a_hosted_field_notes_the_cell_its_caret_is_drawn_in_however_the_value_is_windowed() {
        let caret = input_display_blink("", 0, 5, true).chars().next().unwrap();
        let mut s: Surface<i32> = Surface::new();
        let value = "0123456789abcdefghij";
        // The cursor at the end, mid-value and at the start of a value
        // twice the field's width.
        for cursor in [20, 10, 0] {
            let line = field_display(&mut s, 30, 4, value, cursor, 10, None);
            assert_eq!(line, input_display(value, cursor, 10));
            let at = s.caret_at().expect("the field noted its caret");
            assert_eq!(at.y, 4);
            assert_eq!(line.chars().nth(usize::from(at.x - 30)), Some(caret), "cursor {cursor}: {line:?}");
        }
        // Kana are two cells each: the caret's cell counts them so.
        s.set_composition("にほ");
        let line = field_display(&mut s, 30, 4, value, 20, 10, None);
        let before: String = line.chars().take_while(|c| *c != caret).collect();
        assert!(before.ends_with("にほ"), "the composition before the caret: {line:?}");
        assert_eq!(s.caret_at(), Some(Position { x: 30 + width(&before) as u16, y: 4 }));
        let line = field_display(&mut s, 30, 4, "••", 2, 10, Some('•'));
        assert_eq!(line, format!("••••{caret}"), "a masked field's composition is marks");
        // The bare line notes nothing, for a field placed once measured.
        s.begin_frame();
        assert_eq!(field_line(&s, "ab", 2, 10, None), (format!("abにほ{caret}"), 6));
        assert_eq!(s.caret_at(), None);
    }

    #[test]
    fn a_modal_takes_the_keyboard_from_the_field_beneath_it() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
        let mut s: Surface<i32> = Surface::new();
        terminal
            .draw(|frame| {
                // The page's field, then a modal with none: the field's
                // caret still blinks beside it, but it has no keyboard.
                s.caret();
                s.note_caret(Position { x: 3, y: 1 });
                modal_frame_on(frame, &mut s, frame.area(), 20, 5, Color::Reset);
                assert_eq!(s.caret_at(), None);
                assert!(s.caret_next_flip().is_some(), "the blink keeps its clock");
                // A field drawn inside the modal has it again.
                s.note_caret(Position { x: 12, y: 5 });
            })
            .unwrap();
        assert_eq!(s.caret_at(), Some(Position { x: 12, y: 5 }));
    }

    #[test]
    fn the_surface_blinks_the_caret_half_a_second_at_a_time() {
        let mut s: Surface<i32> = Surface::new();
        assert!(s.caret_next_flip().is_none(), "no caret drawn, no flip to time");
        s.caret_touch();
        assert!(s.caret(), "solid right after a touch");
        let flip = s.caret_next_flip().expect("a caret drew this frame");
        assert!(flip <= CARET_BLINK && flip > Duration::from_millis(400), "{flip:?}");
        s.caret_backdate(CARET_BLINK + Duration::from_millis(50));
        assert!(!s.caret(), "off in the second half");
        s.caret_backdate(2 * CARET_BLINK + Duration::from_millis(50));
        assert!(s.caret(), "on again in the third");
        s.clear_registries();
        assert!(s.caret_next_flip().is_none(), "the frame's mark clears with the registries");
    }

    /// What a loop that skips unchanged frames redraws for on time alone
    /// (performance audit #102): the caret's flip, a tooltip ripening, the
    /// frame after an overlay came or went — and nothing else.
    #[test]
    fn a_frame_goes_stale_only_on_a_blink_a_ripening_or_an_overlays_change() {
        let mut s: Surface<i32> = Surface::new();
        assert!(s.stale(), "never drawn");
        s.begin_frame();
        assert!(!s.stale(), "drawn, and nothing on a clock");

        // The caret: stale once its phase has turned since the frame.
        s.caret_touch();
        assert!(s.caret());
        assert!(!s.stale(), "the same phase as the frame");
        s.drawn_at = Instant::now().checked_sub(CARET_BLINK + Duration::from_millis(50));
        s.caret_since = s.drawn_at;
        assert!(s.stale(), "blinked off since the frame");
        s.begin_frame();
        assert!(!s.stale(), "the next frame drew the flip");

        // A tooltip: stale the moment its dwell ripens, not before or after.
        let tip = Rect { x: 1, y: 1, width: 4, height: 1 };
        s.tip(tip, "a tip");
        s.pointer = Some(Position { x: 2, y: 1 });
        s.dwell_tick();
        assert!(!s.stale(), "still resting");
        if let Some((_, _, since)) = s.dwell.as_mut() {
            *since = Instant::now().checked_sub(TIP_DELAY).unwrap();
        }
        assert!(s.stale(), "ripe since the frame");
        s.begin_frame();
        s.tip(tip, "a tip");
        s.dwell_tick();
        assert!(!s.stale(), "the frame that shows it is not out of date");

        // An overlay: the frame after it arrives and the one after it
        // leaves repaint the pictures beneath; a standing one needs none.
        let menu = Rect { x: 0, y: 0, width: 10, height: 5 };
        s.begin_frame();
        s.overlay(menu);
        assert!(s.stale(), "an overlay just arrived");
        s.begin_frame();
        s.overlay(menu);
        assert!(!s.stale(), "the same overlay standing");
        s.begin_frame();
        assert!(s.stale(), "it just left: the pictures beneath come back next frame");
        s.begin_frame();
        assert!(!s.stale());
    }

    /// A tooltip "hides the instant the pointer leaves" (ui-kit.md,
    /// Tooltip). The dwell is advanced after the frame, so the frame a move
    /// draws holds back the tip the pointer just left; and where the page
    /// turned under a pointer at rest, the frame that showed a tip of
    /// something it no longer has is out of date at once. A loop that skips
    /// unchanged frames left either one standing for up to a second.
    #[test]
    fn a_tooltip_goes_with_the_pointer_and_with_its_target() {
        let tip = Rect { x: 1, y: 1, width: 4, height: 1 };
        let ripe = || {
            let mut s: Surface<i32> = Surface::new();
            s.begin_frame();
            s.tip(tip, "a tip");
            s.pointer = Some(Position { x: 2, y: 1 });
            s.dwell_tick();
            s.dwell_backdate(TIP_DELAY);
            s.begin_frame();
            s.tip(tip, "a tip");
            assert!(s.ripe_tooltip().is_some(), "ripe, and drawn");
            s.dwell_tick();
            assert!(!s.stale(), "it stands as long as the pointer does");
            s
        };
        // Moved within the target: it stays.
        let mut s = ripe();
        s.motion(Position { x: 4, y: 1 });
        assert!(s.ripe_tooltip().is_some());
        // Moved off it: the frame that move draws is without it, and owes
        // no other.
        s.motion(Position { x: 5, y: 1 });
        s.begin_frame();
        s.tip(tip, "a tip");
        assert!(s.ripe_tooltip().is_none(), "the pointer has left");
        s.dwell_tick();
        assert!(!s.stale(), "nothing to take down");
        // Moved onto another target: the new one's dwell starts over.
        let mut s = ripe();
        let other = Rect { x: 9, y: 1, width: 4, height: 1 };
        s.motion(Position { x: 10, y: 1 });
        s.begin_frame();
        s.tip(tip, "a tip");
        s.tip(other, "another");
        assert!(s.ripe_tooltip().is_none());
        s.dwell_tick();
        assert!(s.ripe_tooltip().is_none() && !s.stale());
        // The target gone from under a pointer that never moved.
        let mut s = ripe();
        s.begin_frame();
        s.dwell_tick();
        assert!(s.ripe_tooltip().is_none());
        assert!(s.stale(), "that frame may have shown it: the next takes it down");
        s.begin_frame();
        s.dwell_tick();
        assert!(!s.stale(), "once");
        // Rows that slide under it: another's where the last one was, and
        // that frame said the last one's words.
        let mut s = ripe();
        s.begin_frame();
        s.tip(tip, "another");
        s.dwell_tick();
        assert!(s.stale(), "the next says the new one's");
        s.begin_frame();
        s.tip(tip, "another");
        assert_eq!(s.ripe_tooltip(), Some((tip, "another")));
        s.dwell_tick();
        assert!(!s.stale(), "once");
        // Or one of another size, whose dwell starts over.
        let mut s = ripe();
        s.begin_frame();
        s.tip(Rect { width: 6, ..tip }, "a longer one");
        s.dwell_tick();
        assert!(s.stale() && s.ripe_tooltip().is_none());
    }

    #[test]
    fn the_surface_arms_holds_on_endcaps_and_drags_on_the_track() {
        let mut s: Surface<i32> = Surface::new();
        let bar = Rect { x: 10, y: 5, width: 1, height: 6 };
        s.register_bar(bar, 9, -1, 1, Box::new(|p| p as i32 + 100));
        // Track press: drag arms; drag positions map through the bar.
        s.arm_bars(Position { x: 10, y: 7 });
        assert_eq!(s.drag_action(Position { x: 10, y: 9 }), Some(109));
        s.release();
        // Endcap press: hold arms; the first repeat waits out the delay.
        s.arm_bars(Position { x: 10, y: 10 });
        assert!(s.hold_action().is_none(), "the initial delay gates the first repeat");
        // Capture: motion no longer retargets the pointer.
        s.pointer = Some(Position { x: 10, y: 10 });
        s.motion(Position { x: 9, y: 10 });
        assert_eq!(s.pointer, Some(Position { x: 10, y: 10 }));
        s.release();
        // The instant release is a PHANTOM (Apple Terminal's dialect):
        // near-motion stays pinned, travel resumes hover.
        s.motion(Position { x: 9, y: 10 });
        assert_eq!(s.pointer, Some(Position { x: 10, y: 10 }), "soft capture pins tremor");
        s.motion(Position { x: 20, y: 10 });
        assert_eq!(s.pointer, Some(Position { x: 20, y: 10 }), "hover resumes on travel");
    }

    #[test]
    fn a_phantom_release_leaves_a_soft_capture_and_an_honest_one_does_not() {
        let mut s: Surface<i32> = Surface::new();
        let bar = Rect { x: 10, y: 5, width: 1, height: 6 };
        s.register_bar(bar, 9, -1, 1, Box::new(|p| p as i32));
        // Apple Terminal's dialect: press + instant release.
        s.begin_press(Position { x: 10, y: 5 });
        s.arm_bars(Position { x: 10, y: 5 });
        s.release();
        // Tremor near the press: hover stays pinned.
        s.motion(Position { x: 9, y: 6 });
        assert_eq!(s.pointer, Some(Position { x: 10, y: 5 }), "soft capture pins hover");
        // Travelling away resumes normal hover.
        s.motion(Position { x: 20, y: 5 });
        assert_eq!(s.pointer, Some(Position { x: 20, y: 5 }));
        s.motion(Position { x: 11, y: 5 });
        assert_eq!(s.pointer, Some(Position { x: 11, y: 5 }), "soft capture ended for good");

        // The phantom RE-CLICK at the physical release: near the press,
        // off the bar — swallowed whole.
        s.arm_bars(Position { x: 10, y: 5 });
        s.release();
        assert!(!s.begin_press(Position { x: 9, y: 6 }), "the release re-click is swallowed");
        // A press ON the bar inside the radius is a real step.
        assert!(s.begin_press(Position { x: 10, y: 6 }));
        // A press beyond the radius is a fresh interaction.
        s.arm_bars(Position { x: 10, y: 5 });
        s.release();
        assert!(s.begin_press(Position { x: 20, y: 5 }));
        s.motion(Position { x: 20, y: 6 });
        assert_eq!(s.pointer, Some(Position { x: 20, y: 6 }));

        // An HONEST hold (the release comes late) ends cleanly: no soft
        // capture, hover free right away.
        s.arm_bars(Position { x: 10, y: 5 });
        std::thread::sleep(PHANTOM_RELEASE + Duration::from_millis(20));
        s.release();
        s.motion(Position { x: 9, y: 6 });
        assert_eq!(s.pointer, Some(Position { x: 9, y: 6 }));
    }

    /// A modal's guard drawn after a list's bar takes every press over it:
    /// no held arrow, no thumb's drag and no soft capture arm beneath it,
    /// while the bar's cells beside the guard, and a bar drawn inside the
    /// modal over the list's, arm as ever.
    #[test]
    fn a_click_registered_over_a_bar_after_it_takes_the_press() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let mut s: Surface<i32> = Surface::new();
        // The list's bar: ▲ on 2, the track on 3-6, ▼ on 7. The modal's
        // guard covers rows 5-10, registered after the bar the way an
        // overlay draws after the screen beneath; the modal's own list
        // draws its bar inside, on 6-9, over the list's.
        let list = Rect { x: 10, y: 2, width: 1, height: 6 };
        let guard = Rect { x: 4, y: 5, width: 12, height: 6 };
        let inside = Rect { x: 10, y: 6, width: 1, height: 4 };
        let mut terminal = Terminal::new(TestBackend::new(20, 12)).unwrap();
        terminal
            .draw(|frame| {
                s.begin_frame();
                scroll_list(frame, &mut s, list, 20, 6, 0, -1, 1, |p| p as i32 + 100);
                s.click(guard, 77);
                scroll_list(frame, &mut s, inside, 20, 4, 0, -2, 2, |p| p as i32 + 200);
            })
            .unwrap();

        // The list's track under the guard: the guard has the press.
        let covered = Position { x: 10, y: 5 };
        assert!(s.begin_press(covered));
        assert_eq!(s.hit(covered), Some(77));
        s.arm_bars(covered);
        assert!(!s.holding_bar(), "the guard drawn after the bar wins");
        assert_eq!(s.drag_action(Position { x: 10, y: 3 }), None, "no thumb follows the hand");
        assert_eq!(s.hold_action(), None);
        s.release();
        s.motion(Position { x: 9, y: 5 });
        assert_eq!(s.pointer, Some(Position { x: 9, y: 5 }), "and the instant release left no soft capture");

        // Where the modal's own bar stands over the list's, the press is
        // the modal's bar's: its track jumps and its thumb follows.
        let modal_track = Position { x: 10, y: 7 };
        assert_eq!(s.hit(modal_track), Some(200 + bar_jump(inside, 16, 7) as i32));
        s.arm_bars(modal_track);
        assert!(s.holding_bar());
        assert_eq!(s.drag_action(Position { x: 10, y: 8 }), Some(200 + bar_jump(inside, 16, 8) as i32));
        s.release();

        // Beside the guard the list's bar is its own: ▲ holds, the track
        // drags.
        let up = Position { x: 10, y: 2 };
        assert_eq!(s.hit(up), Some(-1));
        s.arm_bars(up);
        assert!(s.holding_bar(), "the endcap the guard leaves bare arms");
        s.release();
        s.arm_bars(Position { x: 10, y: 3 });
        assert_eq!(s.drag_action(Position { x: 10, y: 4 }), Some(100 + bar_jump(list, 14, 4) as i32));
        s.release();
    }

    /// The acts a test region emits: what it was told, and where.
    fn told(g: Grip, at: Position) -> (Grip, u16, u16) {
        (g, at.x, at.y)
    }

    #[test]
    fn a_drag_region_arms_on_a_press_follows_the_hand_and_ends_on_the_release_anywhere() {
        let mut s: Surface<(Grip, u16, u16)> = Surface::new();
        let rows = Rect { x: 2, y: 3, width: 20, height: 5 };
        s.drag_region(rows, told);
        assert_eq!(s.arm_region(Position { x: 40, y: 3 }), None, "a press beside the region takes nothing");
        assert!(!s.gripping());
        assert_eq!(s.arm_region(Position { x: 5, y: 4 }), Some((Grip::Press, 5, 4)));
        assert!(s.gripping());
        assert_eq!(s.drag_action(Position { x: 6, y: 6 }), Some((Grip::Drag, 6, 6)));
        assert_eq!(s.drag_action(Position { x: 70, y: 0 }), Some((Grip::Drag, 70, 0)), "the hand may leave the region");
        assert_eq!(s.release_at(Position { x: 70, y: 30 }), Some((Grip::Release, 70, 30)), "and let go anywhere");
        assert!(!s.gripping());
        assert_eq!(s.drag_action(Position { x: 6, y: 6 }), None, "nothing follows the hand after the release");
        assert_eq!(s.release_at(Position { x: 6, y: 6 }), None, "a second release tells nobody");
    }

    #[test]
    fn a_grip_holds_the_pointer_like_a_thumb_drag() {
        let mut s: Surface<(Grip, u16, u16)> = Surface::new();
        s.drag_region(Rect { x: 0, y: 0, width: 10, height: 4 }, told);
        let press = Position { x: 3, y: 1 };
        assert!(s.begin_press(press));
        s.arm_region(press);
        s.motion(Position { x: 30, y: 9 });
        assert_eq!(s.pointer, Some(press), "hover stays at the press while gripping");
        s.release_at(Position { x: 30, y: 9 });
        s.motion(Position { x: 30, y: 9 });
        assert_eq!(s.pointer, Some(Position { x: 30, y: 9 }), "free after the release");
    }

    #[test]
    fn a_click_registered_over_a_region_after_it_takes_the_press() {
        let mut s: Surface<(Grip, u16, u16)> = Surface::new();
        let rows = Rect { x: 0, y: 0, width: 20, height: 6 };
        let focus = (Grip::Release, 99, 99);
        s.click(rows, focus);
        s.drag_region(rows, told);
        let catcher = (Grip::Release, 77, 77);
        s.click(Rect { x: 10, y: 2, width: 10, height: 4 }, catcher);
        let under_menu = Position { x: 12, y: 3 };
        assert_eq!(s.hit(under_menu), Some(catcher));
        assert_eq!(s.arm_region(under_menu), None, "the catcher drawn after the region wins");
        assert!(!s.gripping());
        let on_a_line = Position { x: 4, y: 3 };
        assert_eq!(s.hit(on_a_line), Some(focus), "the region is transparent to the click drawn before it");
        assert_eq!(s.arm_region(on_a_line), Some((Grip::Press, 4, 3)));
    }

    #[test]
    fn regions_clear_with_the_registries_and_a_grip_outlives_its_frame() {
        let mut s: Surface<(Grip, u16, u16)> = Surface::new();
        let rows = Rect { x: 0, y: 0, width: 20, height: 6 };
        s.begin_frame();
        s.drag_region(rows, told);
        s.arm_region(Position { x: 1, y: 1 });
        s.begin_frame();
        assert_eq!(s.drag_action(Position { x: 2, y: 2 }), Some((Grip::Drag, 2, 2)), "the grip keeps its own act");
        assert_eq!(s.arm_region(Position { x: 1, y: 1 }), None, "the next frame drew no region");
        s.release();
        assert!(!s.gripping(), "the plain release drops the grip");
        assert_eq!(s.drag_action(Position { x: 2, y: 2 }), None);
    }

    #[test]
    fn a_quick_click_on_a_region_leaves_no_soft_capture() {
        let mut s: Surface<(Grip, u16, u16)> = Surface::new();
        s.drag_region(Rect { x: 0, y: 0, width: 20, height: 6 }, told);
        let press = Position { x: 5, y: 2 };
        assert!(s.begin_press(press));
        s.arm_region(press);
        s.release_at(press);
        assert!(s.begin_press(Position { x: 6, y: 2 }), "a press one cell away is a press, not a phantom");
        s.motion(Position { x: 6, y: 3 });
        assert_eq!(s.pointer, Some(Position { x: 6, y: 3 }), "hover is free at once");
    }

    #[test]
    fn a_modal_centres_in_its_area_wherever_the_area_starts() {
        let origin = Rect { x: 0, y: 0, width: 100, height: 30 };
        assert_eq!(
            modal_rect(origin, 60, 10, 10),
            Rect { x: 20, y: 10, width: 60, height: 10 },
            "an area at the origin puts the modal exactly where it always sat"
        );
        assert_eq!(modal_rect(origin, 60, 6, 10), Rect { x: 20, y: 10, width: 60, height: 6 }, "a growing modal keeps its top edge");
        let hosted = Rect { x: 17, y: 1, width: 83, height: 23 };
        let r = modal_rect(hosted, 60, 10, 10);
        assert_eq!(r, Rect { x: 17 + 11, y: 1 + 6, width: 60, height: 10 });
        assert!(hosted.contains(Position { x: r.x, y: r.y }) && r.right() <= hosted.right() && r.bottom() <= hosted.bottom());
        let short = Rect { x: 17, y: 1, width: 83, height: 17 };
        let r = modal_rect(short, 84, 22, 22);
        assert_eq!(r, Rect { x: 19, y: 2, width: 79, height: 15 }, "a form taller and wider than the area clamps inside it");
    }

    /// Over a page of letters two cells wide the left side of a window, a
    /// tooltip or a band falls on the second cell of some, where a terminal
    /// draws the letter and never the side: it had a hole there. What the
    /// terminal gets has the whole side, and the letters clear of it.
    #[test]
    fn a_boxs_side_stands_whole_over_a_page_of_wide_letters() {
        // What a terminal holds once `draw` has gone over the page.
        let over = |draw: &dyn Fn(&mut Frame) -> Rect| {
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 12)).unwrap();
            let mut rect = Rect::default();
            terminal
                .draw(|frame| {
                    let page = vec![Line::from("\u{63a5}\u{7d9a}\u{4e2d}".repeat(10)); 12];
                    frame.render_widget(Paragraph::new(page), frame.area());
                    rect = draw(frame);
                })
                .unwrap();
            (rect, terminal.backend().buffer().clone())
        };
        let mut met = [0; 2];
        for x in 10..14 {
            let window = |frame: &mut Frame| {
                let rect = Rect { x, y: 3, width: 20, height: 5 };
                frame_at(frame, rect, Color::Blue);
                rect
            };
            let tooltip = |frame: &mut Frame| {
                let area = frame.area();
                draw_tooltip(frame, area, Rect { x: x + 10, y: 3, width: 4, height: 1 }, "a word")
            };
            for (what, (rect, got)) in [("a window", over(&window)), ("a tooltip", over(&tooltip))] {
                let side = |x: u16| (rect.top()..rect.bottom()).map(|y| got[(x, y)].symbol().to_string()).collect::<String>();
                let sides = format!("\u{256d}{}\u{2570}", "\u{2502}".repeat(usize::from(rect.height) - 2));
                assert_eq!(side(rect.x), sides, "{what} at {}: its side", rect.x);
                // The page's letters start on the even columns.
                let clear = rect.x % 2 == 0;
                met[usize::from(clear)] += 1;
                let letter = got[(rect.x - if clear { 2 } else { 1 }, rect.y)].symbol().to_string();
                assert_eq!(width(&letter) > 1, clear, "{what} at {}: {letter:?} beside it", rect.x);
            }
            let band = |frame: &mut Frame| {
                let rect = Rect { x, y: 3, width: 20, height: 5 };
                blank(frame, rect);
                rect
            };
            let (rect, got) = over(&band);
            assert!((rect.top()..rect.bottom()).all(|y| x % 2 == 0 || got[(x - 1, y)].symbol() == " "), "a band at {x}: no letter reaches into it");
        }
        assert!(met.iter().all(|n| *n >= 2), "both kinds of column were met: {met:?}");
    }

    /// A mark survives nothing: a layer that drops the registries after it
    /// leaves it not kept, every click there is then counts as after it,
    /// and nothing registered before it hits between it and a later mark;
    /// the overlays are counted across the drop, since they are never
    /// dropped. A new frame starts the count again.
    #[test]
    fn a_mark_counts_what_came_after_it_across_a_layer_that_drops_the_registries() {
        let mut s: Surface<u8> = Surface::new();
        s.begin_frame();
        let cell = |x| Rect { x, y: 0, width: 1, height: 1 };
        s.click(cell(0), 1);
        let first = s.mark();
        s.click(cell(1), 2);
        s.click(cell(2), 3);
        let second = s.mark();
        s.click(cell(1), 4);
        assert!(s.kept(first));
        assert_eq!(s.clicks_since(first), [(cell(1), 2), (cell(2), 3), (cell(1), 4)]);
        assert_eq!(s.clicks_since(second), [(cell(1), 4)]);
        let at = |x| Position { x, y: 0 };
        assert_eq!(s.hit_between(at(2), first, second), Some((cell(2), 3)), "registered between the two");
        assert_eq!(s.hit_between(at(1), first, second), None, "covered by a click after them");
        assert_eq!(s.hit_between(at(0), first, second), None, "registered before them");

        s.overlay(cell(5));
        let before = s.mark();
        s.overlay(cell(6));
        s.clear_registries();
        s.click(cell(7), 9);
        s.overlay(cell(8));
        assert!(!s.kept(first) && !s.kept(before), "a drop after a mark leaves it not kept");
        assert_eq!(s.clicks_since(first), [(cell(7), 9)], "every click there is: no stale index into the layer's");
        assert_eq!(s.clicks_since(second), [(cell(7), 9)], "and no slice past their end");
        assert_eq!(s.hit_between(at(7), first, second), None);
        assert_eq!(s.overlays_since(before), [cell(6), cell(8)], "the overlays across the drop");
        assert_eq!(s.overlays_since(Mark::default()), [cell(5), cell(6), cell(8)]);
        let after = s.mark();
        assert!(s.kept(after));
        assert!(s.clicks_since(after).is_empty());
        s.begin_frame();
        assert_eq!(s.mark(), Mark::default(), "a frame starts with nothing registered and nothing dropped");
    }

    /// A modal that clears its room's band registers the band as its
    /// overlay, told to the watcher and given by `overlays_since` as ever
    /// (the covers stand down under it and the chrome is cut round it),
    /// while `windows_since` gives the window inside it in its place, and
    /// every other overlay as itself: what a scrim is cut round, so the
    /// band's blank ground dims with the screen and the window alone stands
    /// bright. A drop of the registries keeps it, as it keeps the overlays;
    /// the next frame forgets it. A band given as itself would leave a
    /// bright stripe across the room either side of the window.
    #[test]
    fn a_modal_that_clears_a_band_says_where_its_window_stands() {
        use std::sync::{Arc, Mutex};
        let heard = Arc::new(Mutex::new(Vec::new()));
        let mut s: Surface<u8> = Surface::new();
        let ear = heard.clone();
        s.watch_overlays(move |rect| ear.lock().unwrap().push(rect));
        s.begin_frame();
        let menu = Rect { x: 2, y: 0, width: 10, height: 1 };
        s.overlay(menu);
        let mark = s.mark();
        let band = Rect { x: 17, y: 10, width: 80, height: 10 };
        let window = Rect { x: 24, y: 10, width: 66, height: 10 };
        s.overlay_banded(band, window);
        let tip = Rect { x: 30, y: 12, width: 12, height: 3 };
        s.overlay(tip);
        assert_eq!(*heard.lock().unwrap(), [menu, band, tip], "the watcher hears the band");
        assert_eq!(s.overlays_since(mark), [band, tip], "the band is the overlay");
        assert_eq!(s.windows_since(mark), [window, tip], "the window stands for its band");
        assert_eq!(s.windows_since(Mark::default()), [menu, window, tip]);
        assert!(s.windows_since(s.mark()).is_empty());
        s.clear_registries();
        assert_eq!(s.windows_since(mark), [window, tip], "across a drop of the registries");

        s.begin_frame();
        assert!(s.covered_last_frame(Rect { x: 17, y: 10, width: 1, height: 1 }), "the band's ground is covered");
        s.overlay(band);
        assert_eq!(s.windows_since(Mark::default()), [band], "a new frame forgets the band's window");
    }

    #[test]
    fn blank_clears_the_rect_and_nothing_else() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let mut terminal = Terminal::new(TestBackend::new(20, 8)).unwrap();
        let rect = Rect { x: 4, y: 2, width: 6, height: 3 };
        terminal
            .draw(|frame| {
                let all = frame.area();
                for y in all.top()..all.bottom() {
                    for x in all.left()..all.right() {
                        frame.buffer_mut()[(x, y)].set_symbol("x");
                    }
                }
                blank(frame, rect);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        for y in 0..8 {
            for x in 0..20 {
                let want = if rect.contains(Position { x, y }) { " " } else { "x" };
                assert_eq!(buffer[(x, y)].symbol(), want, "cell ({x}, {y})");
            }
        }
    }

    #[test]
    fn hits_prefer_the_last_drawn_rect() {
        let mut s: Surface<i32> = Surface::new();
        s.click(Rect { x: 0, y: 0, width: 10, height: 1 }, 1);
        s.click(Rect { x: 4, y: 0, width: 2, height: 1 }, 2);
        assert_eq!(s.hit(Position { x: 5, y: 0 }), Some(2), "the overlay wins");
        assert_eq!(s.hit(Position { x: 1, y: 0 }), Some(1));
        assert_eq!(s.hit(Position { x: 50, y: 0 }), None);
    }

    // ── Apple Terminal's release echo ────────────────────────────────────

    const LEFT_DOWN: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
    const LEFT_UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);

    fn pos(x: u16, y: u16) -> Position {
        Position { x, y }
    }

    /// A host's mouse routine in miniature, in the GUI's order: the echo
    /// filter first, then a left press asks [`Surface::begin_press`],
    /// dispatches its hit (recorded in `acted`) and arms the bars; a
    /// release ends the capture; a move moves the hover.
    fn drive(s: &mut Surface<i32>, kind: MouseEventKind, at: Position, acted: &mut Vec<i32>) {
        if s.swallow_echo(kind, at) {
            return;
        }
        match kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if !s.begin_press(at) {
                    return;
                }
                if let Some(act) = s.hit(at) {
                    acted.push(act);
                }
                s.arm_bars(at);
            }
            MouseEventKind::Up(_) => s.release(),
            MouseEventKind::Moved | MouseEventKind::Drag(_) => s.motion(at),
            _ => {}
        }
    }

    /// Apple Terminal's report of one press: the instant pair (and, later,
    /// the same again where the hand lets go — the echo).
    fn pair(s: &mut Surface<i32>, at: Position, acted: &mut Vec<i32>) {
        drive(s, LEFT_DOWN, at, acted);
        drive(s, LEFT_UP, at, acted);
    }

    /// A button at the top left and, far from it, a sheet's item.
    fn buttons(apple: bool) -> Surface<i32> {
        let mut s: Surface<i32> = Surface::new();
        s.set_echo_dialect(apple);
        s.click(Rect { x: 0, y: 0, width: 10, height: 1 }, 1);
        s.click(Rect { x: 40, y: 10, width: 20, height: 5 }, 2);
        s
    }

    #[test]
    fn the_dialect_is_apple_terminals_alone() {
        let env = |value: Option<&'static str>| move |name: &str| (name == "TERM_PROGRAM").then_some(value).flatten().map(str::to_string);
        assert!(dialect_from_env(env(Some("Apple_Terminal"))));
        for other in ["iTerm.app", "ghostty", "WezTerm", "tmux", "vscode"] {
            assert!(!dialect_from_env(env(Some(other))), "{other}");
        }
        assert!(!dialect_from_env(env(None)), "ssh and the rest name no terminal");
        assert!(!dialect_from_env(|name| (name == "WT_SESSION").then(|| "x".to_string())), "Windows Terminal");
    }

    #[test]
    fn in_apple_terminal_a_clicks_echo_is_swallowed_press_and_release() {
        let mut s = buttons(true);
        let press = pos(3, 0);
        assert!(!s.swallow_echo(LEFT_DOWN, press), "the click's own press is real");
        assert!(!s.swallow_echo(LEFT_UP, press), "and its instant release");
        assert!(s.echo.awaiting(), "the instant pair awaits its echo");
        assert!(!s.swallow_echo(MouseEventKind::Moved, pos(4, 0)), "the held button's motion passes");
        assert!(s.swallow_echo(LEFT_DOWN, pos(4, 0)), "the echo's press is swallowed");
        assert!(s.swallow_echo(LEFT_UP, pos(4, 0)), "and so is its release");
        assert!(!s.echo.awaiting());
        // The next click is real again.
        assert!(!s.swallow_echo(LEFT_DOWN, press));
        assert!(!s.swallow_echo(LEFT_UP, press));
        // Through a host: the click acts once.
        let mut acted = Vec::new();
        let mut s = buttons(true);
        pair(&mut s, press, &mut acted);
        pair(&mut s, press, &mut acted);
        assert_eq!(acted, [1], "the echo fires nothing");
    }

    #[test]
    fn the_echo_near_the_press_is_swallowed_however_late_it_comes() {
        let mut s = buttons(true);
        let mut acted = Vec::new();
        pair(&mut s, pos(3, 0), &mut acted);
        s.echo_backdate(ECHO_WAIT + Duration::from_secs(5));
        let near = pos(3 + SOFT_RADIUS, SOFT_RADIUS);
        assert!(s.swallow_echo(LEFT_DOWN, near), "a press held in place a long while is one click");
        assert!(s.swallow_echo(LEFT_UP, near));
        assert_eq!(acted, [1]);
    }

    #[test]
    fn the_echo_far_from_the_press_within_the_wait_is_swallowed() {
        let mut s = buttons(true);
        let mut acted = Vec::new();
        pair(&mut s, pos(3, 0), &mut acted);
        // The hand wandered onto the sheet's item before it let go.
        assert!(s.swallow_echo(LEFT_DOWN, pos(45, 12)), "the release is no click on what it ended over");
        assert!(s.swallow_echo(LEFT_UP, pos(45, 12)));
        assert_eq!(acted, [1]);
    }

    #[test]
    fn a_press_far_away_after_the_wait_is_real() {
        let mut s = buttons(true);
        let mut acted = Vec::new();
        pair(&mut s, pos(3, 0), &mut acted);
        s.echo_backdate(ECHO_WAIT + Duration::from_millis(10));
        assert!(!s.swallow_echo(LEFT_DOWN, pos(45, 12)), "a lost echo costs no click after the wait");
        assert!(!s.swallow_echo(LEFT_UP, pos(45, 12)));
        assert!(s.echo.awaiting(), "and that click awaits its own echo");
        // Through a host: both clicks act.
        let mut s = buttons(true);
        let mut acted = Vec::new();
        pair(&mut s, pos(3, 0), &mut acted);
        s.echo_backdate(ECHO_WAIT + Duration::from_millis(10));
        pair(&mut s, pos(45, 12), &mut acted);
        assert_eq!(acted, [1, 2]);
    }

    #[test]
    fn two_quick_clicks_act_exactly_twice() {
        // On one control: pair, echo, pair, echo.
        let mut s = buttons(true);
        let mut acted = Vec::new();
        for _ in 0..2 {
            pair(&mut s, pos(3, 0), &mut acted);
            pair(&mut s, pos(3, 0), &mut acted);
        }
        assert_eq!(acted, [1, 1]);
        // And on two: each acts once, its echo nothing.
        let mut s = buttons(true);
        let mut acted = Vec::new();
        pair(&mut s, pos(3, 0), &mut acted);
        pair(&mut s, pos(3, 0), &mut acted);
        pair(&mut s, pos(45, 12), &mut acted);
        pair(&mut s, pos(45, 12), &mut acted);
        assert_eq!(acted, [1, 2]);
    }

    #[test]
    fn a_slow_press_awaits_no_echo() {
        // A real terminal's click: the release comes after a human pause.
        let mut s = buttons(true);
        assert!(!s.swallow_echo(LEFT_DOWN, pos(3, 0)));
        s.echo_backdate(PHANTOM_RELEASE + Duration::from_millis(10));
        assert!(!s.swallow_echo(LEFT_UP, pos(3, 0)));
        assert!(!s.echo.awaiting(), "a slow press is no instant pair");
        assert!(!s.swallow_echo(LEFT_DOWN, pos(3, 0)), "the next press is real");
    }

    #[test]
    fn only_the_left_buttons_press_and_release_are_ever_claimed() {
        let mut s = buttons(true);
        let mut acted = Vec::new();
        pair(&mut s, pos(3, 0), &mut acted);
        for kind in [
            MouseEventKind::Moved,
            MouseEventKind::Drag(MouseButton::Left),
            MouseEventKind::ScrollDown,
            MouseEventKind::ScrollUp,
            MouseEventKind::Down(MouseButton::Right),
            MouseEventKind::Up(MouseButton::Right),
            MouseEventKind::Down(MouseButton::Middle),
        ] {
            assert!(!s.swallow_echo(kind, pos(3, 0)), "{kind:?}");
        }
        assert!(s.echo.awaiting(), "none of them is the echo");
        assert!(s.swallow_echo(LEFT_DOWN, pos(3, 0)));
    }

    #[test]
    fn outside_apple_terminal_nothing_is_swallowed() {
        // A trackpad tap in iTerm2 or Ghostty: a near-instant pair with no
        // echo. The second tap of a double click is real.
        let mut s = buttons(false);
        let mut acted = Vec::new();
        pair(&mut s, pos(3, 0), &mut acted);
        for kind in [LEFT_DOWN, LEFT_UP] {
            assert!(!s.swallow_echo(kind, pos(3, 0)), "{kind:?}");
        }
        let mut s = buttons(false);
        let mut acted = Vec::new();
        pair(&mut s, pos(3, 0), &mut acted);
        pair(&mut s, pos(3, 0), &mut acted);
        pair(&mut s, pos(45, 12), &mut acted);
        assert_eq!(acted, [1, 1, 2], "every tap acts");
        // The filter on its own, off by default.
        let mut filter = EchoFilter::default();
        assert!(!filter.swallow(LEFT_DOWN, pos(0, 0)) && !filter.swallow(LEFT_UP, pos(0, 0)));
        assert!(!filter.swallow(LEFT_DOWN, pos(0, 0)) && !filter.swallow(LEFT_UP, pos(0, 0)));
    }

    /// A list's rows with its bar beside them, the way `scroll_list` draws
    /// one: the rows' click (7), then the bar's own cells (▲ -1, the
    /// track's jump 100 + row, ▼ 1), then the bar.
    fn list_with_bar(apple: bool) -> (Surface<i32>, Rect) {
        let mut s: Surface<i32> = Surface::new();
        s.set_echo_dialect(apple);
        let bar = Rect { x: 10, y: 5, width: 1, height: 6 };
        s.click(Rect { x: 0, y: 5, width: 10, height: 6 }, 7);
        s.click(Rect { x: 10, y: 5, width: 1, height: 1 }, -1);
        s.click(Rect { x: 10, y: 6, width: 1, height: 4 }, 100);
        s.click(Rect { x: 10, y: 10, width: 1, height: 1 }, 1);
        s.register_bar(bar, 9, -1, 1, Box::new(|p| p as i32 + 100));
        (s, bar)
    }

    #[test]
    fn the_bar_soft_capture_is_the_same_in_apple_terminal_and_out_of_it() {
        for apple in [false, true] {
            let (mut s, _) = list_with_bar(apple);
            let mut acted = Vec::new();
            let up = pos(10, 5);
            // ▲ as an instant pair: one step, and a soft capture — no hold.
            pair(&mut s, up, &mut acted);
            assert_eq!(acted, [-1], "apple {apple}");
            assert!(!s.holding_bar() && s.hold_action().is_none(), "holds cannot repeat (apple {apple})");
            // Tremor near the press: hover stays pinned.
            drive(&mut s, MouseEventKind::Moved, pos(9, 6), &mut acted);
            assert_eq!(s.pointer, Some(up), "soft capture pins hover (apple {apple})");
            // The release re-click beside the bar: swallowed whole.
            pair(&mut s, pos(9, 6), &mut acted);
            assert_eq!(acted, [-1], "the re-click acts on nothing (apple {apple})");
            drive(&mut s, MouseEventKind::Moved, pos(9, 6), &mut acted);
            assert_eq!(s.pointer, Some(up), "and the pin holds (apple {apple})");
            // A press beyond the radius is a real one, and ends it.
            pair(&mut s, pos(20, 5), &mut acted);
            drive(&mut s, MouseEventKind::Moved, pos(9, 6), &mut acted);
            assert_eq!(s.pointer, Some(pos(9, 6)), "the far press ended it (apple {apple})");
            pair(&mut s, pos(20, 5), &mut acted); // its release's echo
            // Travelling away resumes hover, for good.
            pair(&mut s, up, &mut acted);
            pair(&mut s, pos(9, 6), &mut acted); // the echo, beside the bar
            drive(&mut s, MouseEventKind::Moved, pos(20, 5), &mut acted);
            assert_eq!(s.pointer, Some(pos(20, 5)), "hover resumes on travel (apple {apple})");
            drive(&mut s, MouseEventKind::Moved, pos(11, 5), &mut acted);
            assert_eq!(s.pointer, Some(pos(11, 5)), "soft capture ended for good (apple {apple})");
            assert_eq!(acted, [-1, -1], "apple {apple}");
            // An honest hold (the release comes late) leaves no soft capture.
            drive(&mut s, LEFT_DOWN, up, &mut acted);
            std::thread::sleep(PHANTOM_RELEASE + Duration::from_millis(20));
            drive(&mut s, LEFT_UP, up, &mut acted);
            drive(&mut s, MouseEventKind::Moved, pos(9, 6), &mut acted);
            assert_eq!(s.pointer, Some(pos(9, 6)), "apple {apple}");
        }
    }

    /// Where the two dialects part on a bar: in Apple Terminal the echo is
    /// the filter's, so a click on ▲ steps once — not twice, as a re-click
    /// landing back on the bar did — and a press beside the bar after the
    /// echo is a real press, which the soft capture alone took for a
    /// second phantom.
    #[test]
    fn in_apple_terminal_a_bar_click_steps_once_and_the_press_after_its_echo_is_real() {
        let (mut s, _) = list_with_bar(true);
        let mut acted = Vec::new();
        pair(&mut s, pos(10, 5), &mut acted);
        pair(&mut s, pos(10, 5), &mut acted);
        assert_eq!(acted, [-1], "one click, one step");
        pair(&mut s, pos(9, 6), &mut acted);
        assert_eq!(acted, [-1, 7], "the row beside the bar takes its click");
        // Out of the dialect, as it always was.
        let (mut s, _) = list_with_bar(false);
        let mut acted = Vec::new();
        pair(&mut s, pos(10, 5), &mut acted);
        pair(&mut s, pos(10, 5), &mut acted);
        pair(&mut s, pos(9, 6), &mut acted);
        assert_eq!(acted, [-1, -1], "a press on the bar steps; one beside it inside the radius is a phantom");
    }
}
