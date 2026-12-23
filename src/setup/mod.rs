//! First-run setup wizard: `mstream-player setup`.
//!
//! Five screens against a freshly installed mStream server — folders, first
//! login, opt-ins, Quick Connect — driven entirely through the server's admin
//! API on the fresh install's zero-account window (every request is an
//! implicit admin until the wizard creates the first user, at which point it
//! logs in and continues with the token).
//!
//! The look is the "airy minimal" direction from the design canvas: one
//! centered column, sparse rounded borders, frame-emphasis buttons that
//! brighten under the pointer, and a FIXED palette (see [`theme`]) so the
//! screens look the same in every terminal that can carry it.
//! Mouse-first — every control is clickable — and every action has
//! a key. All decisions live in [`Wizard`]; the loop below only folds in
//! the worker's answers, draws, hands the worker one queued server call
//! per pass (after the draw, so the "working…" frame is on screen while
//! the call runs), and reads input.

/// The wizard in character cells: its drawing half, for a terminal and
/// for the window's grid alike. This module is its model.
mod cells;
/// The wizard drawn by egui, in the desktop window's panel over the whole
/// grid: its other drawing half, which face.rs hosts.
#[cfg(feature = "window")]
mod egui_view;
#[cfg(feature = "window")]
pub(crate) mod face;
pub mod picker;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use clap::Args;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event as TermEvent, KeyCode, KeyEvent,
    KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::Position;

use tui_input::Input;
use tui_input::backend::crossterm::EventHandler;

use crate::api::{ApiError, Client};
use crate::config;
use rust_i18n::t;

use crate::kit::{
    self, GroundGuard, POINTER_RESET, Surface, set_pointer_shape, theme,
};
use crate::kit::pace::{Expecting, REDRAW_ANYWAY};

/// How long to wait for input before the next pass anyway: the resolution
/// of the progress poll's clock, the held arrow's and the tooltip's.
const POLL: Duration = Duration::from_millis(100);
/// How often the Done screen re-asks for scan progress.
const PROGRESS_EVERY: Duration = Duration::from_millis(1500);
/// How often it re-asks once the server has said [`IDLE_REPORTS`] times in
/// a row that everything is idle (performance audit #116). Every status
/// answer makes the server work out enrichment coverage the wizard throws
/// away, and its memo of that lasts fifteen seconds: a poll every second
/// and a half kept a full recompute going every fifteen for as long as the
/// wizard stayed open. At four memos' length a scan the server starts on
/// its own still shows within the minute.
const PROGRESS_IDLE_EVERY: Duration = Duration::from_secs(60);
/// Idle reports in a row before the poll backs off: enrichment can be
/// queued a beat after the file scan drains, so one idle between them is
/// not the end of the story.
const IDLE_REPORTS: u8 = 2;
/// The one vpath name a single folder gets without being asked.
const SINGLE_NAME: &str = "media";

/// Every language the mobile app ships, as (locale code, autonym) — the
/// wizard translates to exactly this set. English is index 0, the
/// fallback and the one human-written entry; the rest are machine
/// translations and say so when chosen.
pub(crate) const LANGS: [(&str, &str); 10] = [
    ("en", "English"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("fr", "Français"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("ru", "Русский"),
    ("zh", "中文"),
];

/// Detect and APPLY the boot language — `MSTREAM_SETUP_LANG`, then the
/// system locale, then English — returning its [`LANGS`] index.
pub(crate) fn boot_language() -> usize {
    let lang = detect_lang(std::env::var("MSTREAM_SETUP_LANG").ok(), sys_locale::get_locale());
    rust_i18n::set_locale(LANGS[lang].0);
    lang
}

/// The language to start in: `MSTREAM_SETUP_LANG` when set (tests, and an
/// explicit user override), else the system locale's base language when
/// the set covers it, else English.
pub(crate) fn detect_lang(env: Option<String>, system: Option<String>) -> usize {
    let pick = |code: &str| {
        let base = code.split(['-', '_', '.']).next().unwrap_or(code).to_ascii_lowercase();
        LANGS.iter().position(|(c, _)| *c == base)
    };
    env.and_then(|c| pick(&c)).or_else(|| system.and_then(|c| pick(&c))).unwrap_or(0)
}

#[derive(Args)]
pub struct SetupArgs {
    /// The server to configure — a fresh desktop install listens here
    #[arg(long, default_value = "http://localhost:3000")]
    server: String,

    /// Token for a server that already has accounts (testing)
    #[arg(long, hide = true)]
    token: Option<String>,

    /// The wizard in the player's own window (setup/face.rs) instead of
    /// this terminal, as `gui --window` is the GUI's. Only in a build with
    /// the `window` feature; the terminal releases' CLI has no such flag,
    /// so asking for one is clap's usage error there.
    #[cfg(feature = "window")]
    #[arg(long, hide = true)]
    pub(crate) window: bool,
}

// ── State ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    Folders,
    Login,
    Extras,
    Done,
}

impl Screen {
    /// The 1-of-4 step this screen is, for the footer.
    fn step(self) -> u8 {
        match self {
            Screen::Folders => 1,
            Screen::Extras => 2,
            Screen::Login => 3,
            Screen::Done => 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Modal {
    None,
    /// The public-mode tradeoff, shown when Skip is chosen on Login.
    SkipWarning,
    /// The server-side directory browser (native picker unavailable, or
    /// chosen on purpose — it is the only browse that works over SSH).
    Browser(Browse),
    /// Typing an absolute path by hand, with server-fed tab completion.
    PathEntry(PathDraft),
    /// The language picker, from the folders screen's top-left selector.
    /// Carries its keyboard cursor.
    Language(usize),
}

/// The type-a-path modal's state: the text, plus a cached listing of the
/// directory the text currently sits in, from which suggestions derive.
#[derive(Debug, Clone, Default)]
pub(crate) struct PathDraft {
    /// The line editor (tui-input): value + cursor + the readline ops.
    pub text: Input,
    /// The dir-part the cached entries belong to (as derived from the text).
    pub listed_for: String,
    /// The server-resolved absolute form of that dir (what accepts build on).
    pub listed_path: String,
    pub entries: Vec<String>,
    /// Keyboard cursor within the CURRENT suggestion list, if any.
    pub sel: Option<usize>,
    /// First visible suggestion row — the list windows like the folders
    /// table, following the keyboard cursor past the fold.
    pub scroll: usize,
    /// Last frame's cursor — the view yanks only when it moves.
    pub sel_anchor: Option<usize>,
    /// Why the current dir-part could not be listed — silence would read
    /// as "no autocomplete here", so the failure is said out loud.
    pub error: Option<String>,
}

impl PartialEq for PathDraft {
    fn eq(&self, other: &Self) -> bool {
        self.text.value() == other.text.value()
            && self.text.cursor() == other.text.cursor()
            && self.listed_for == other.listed_for
            && self.listed_path == other.listed_path
            && self.entries == other.entries
            && self.sel == other.sel
            && self.scroll == other.scroll
            && self.sel_anchor == other.sel_anchor
            && self.error == other.error
    }
}
impl Eq for PathDraft {}

impl PathDraft {
    /// The entries that match the current partial segment, in order —
    /// borrowed, never copied: a listing can run to thousands of folders,
    /// and the modal shows six. Cloning them all was a string allocation
    /// per folder on every frame and every cursor key (performance audit
    /// #115); only an accepted one is copied now.
    pub fn suggestions(&self) -> impl Iterator<Item = &str> {
        let (_, partial) = split_input(self.text.value());
        self.entries.iter().map(String::as_str).filter(move |e| starts_with_fold(e, &partial))
    }

    /// How many entries match: the list's length, for the cursor keys, the
    /// scrollbar and the modal's height.
    pub fn suggestion_count(&self) -> usize {
        self.suggestions().count()
    }

    /// Suggestion `i`, when there is one.
    pub fn suggestion(&self, i: usize) -> Option<&str> {
        self.suggestions().nth(i)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Browse {
    /// The server-native absolute path currently listed.
    pub path: String,
    pub dirs: Vec<String>,
    pub sel: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Folder {
    pub path: String,
    pub name: String,
    /// A name the user typed survives resyncs; derived ones follow the
    /// one-folder-is-media rule as folders come and go.
    pub named_by_user: bool,
    /// Already PUT to the server (a failed batch retries only the rest).
    pub committed: bool,
    /// What the LOCAL filesystem says about this path — advisory only:
    /// warnings never block Continue (a remote server may still know a
    /// path this machine does not), the server has final say at commit.
    pub check: FolderCheck,
    /// The canonical local path (symlinks resolved), once validated —
    /// the basis for duplicate and nesting detection.
    pub canonical: Option<String>,
    /// The path of another chosen folder this one sits INSIDE (the
    /// server would scan these files twice). Recomputed as folders come
    /// and go.
    pub nested_in: Option<String>,
}

impl Folder {
    /// What is wrong with this folder, as its row says it: the LOCAL
    /// filesystem's verdict, else that it sits inside another chosen
    /// folder. Advisory only, as the check is. Both drawing halves wear it
    /// the same way: the path in gold, these words in its tooltip.
    pub(crate) fn problem(&self) -> Option<String> {
        match self.check {
            FolderCheck::Missing => Some(t!("folders.warn_missing").to_string()),
            FolderCheck::NotADir => Some(t!("folders.warn_file").to_string()),
            FolderCheck::Unreadable => Some(t!("folders.warn_unreadable").to_string()),
            FolderCheck::Ok | FolderCheck::Pending => self.nested_in.is_some().then(|| t!("folders.warn_nested").to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FolderCheck {
    /// Validation still on the worker (or not applicable).
    #[default]
    Pending,
    Ok,
    Missing,
    NotADir,
    Unreadable,
}

/// What the LOCAL filesystem says about a path, plus its canonical form.
/// Runs on the worker: a stat against a dead network mount can hang.
fn validate_path(path: &str) -> (FolderCheck, Option<String>) {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (FolderCheck::Missing, None),
        Err(_) => (FolderCheck::Unreadable, None),
        Ok(meta) if !meta.is_dir() => (FolderCheck::NotADir, None),
        Ok(_) => {
            let canonical = std::fs::canonicalize(path)
                .ok()
                .map(|c| c.to_string_lossy().into_owned());
            (FolderCheck::Ok, canonical)
        }
    }
}

/// Is `child` strictly inside `parent`? (Both canonical; the separator
/// boundary keeps /ab from matching /a.)
fn is_under(child: &str, parent: &str) -> bool {
    child != parent
        && child
            .strip_prefix(parent)
            .is_some_and(|rest| rest.starts_with(['/', '\\']))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoginField {
    Username,
    Password,
    Confirm,
}

/// Everything a click can mean. Rebuilt into a rect registry every draw;
/// the last-drawn rect wins, which is what puts modals above screens.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Act {
    RenameFolder(usize),
    BrowseNative,
    TypePath,
    RemoveFolder,
    RemoveAt(usize),
    ContinueFolders,
    Focus(LoginField),
    CreateAdmin,
    BackToFolders,
    BackToExtras,
    SkipLogin,
    SkipConfirm,
    SkipCancel,
    Toggle(usize),
    ContinueExtras,
    TableScroll(i8),
    PathCancel,
    PathScroll(i8),
    TableScrollTo(usize),
    PathScrollTo(usize),
    BrowseRow(usize),
    BrowseEnter,
    BrowseUp,
    BrowseAdd,
    BrowseCancel,
    PathSuggest(usize),
    /// The store pages for the mobile apps — what the QR is scanned WITH.
    OpenAppStore,
    OpenPlayStore,
    /// The server's admin panel, in the browser.
    OpenAdmin,
    /// The language picker and its choice.
    OpenLanguage,
    SetLanguage(usize),
    Finish,
}

/// The OFFICIAL mobile apps' store pages — the server README's "Official
/// Mobile Apps" section (the open-source mstream_music repo), not the
/// third-party listings beneath it. The iOS URL drops the README's
/// storefront pin so Apple geo-resolves it.
const APP_STORE_URL: &str = "https://apps.apple.com/app/mstream-music/id1455309629";
const PLAY_STORE_URL: &str = "https://play.google.com/store/apps/details?id=mstream.music";

const DONE_ACTIONS: usize = 3;

fn done_action(i: usize) -> Act {
    match i {
        0 => Act::OpenPlayStore,
        1 => Act::OpenAppStore,
        _ => Act::OpenAdmin,
    }
}

/// A server call queued from input handling and handed to the worker right
/// after the next draw, so its "working…" note is on screen while it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Op {
    Ping,
    PickNative,
    OpenBrowser(String),
    BrowseTo(String),
    /// List a directory for the type-a-path modal's suggestions. Quiet:
    /// no busy note, and a failure just leaves the list empty.
    Complete(String),
    Validate(String),
    CommitFolders,
    CreateAdmin,
    CommitExtras,
    LoadDone,
    PollProgress,
}

impl Op {
    /// The Folders screen's own ops: a folder picked, or the list sent.
    fn is_of_the_folders(&self) -> bool {
        matches!(self, Op::PickNative | Op::OpenBrowser(_) | Op::BrowseTo(_) | Op::CommitFolders)
    }
}

/// What the worker sends back for each [`Op`].
pub(crate) enum Done {
    /// Reachability, plus the folders the server ALREADY has (vpath name,
    /// server path) so a reopened wizard shows reality instead of
    /// re-deriving names that collide server-side. The list has a result
    /// of its own: a server that answers can still refuse it, or fail at
    /// it, which is not a server with no folders.
    Ping(Result<Result<Vec<(String, String)>, ApiError>, ApiError>),
    Picked(picker::Pick),
    Browsed(Result<crate::api::types::DirListing, String>),
    Completed { dir: String, listing: Result<crate::api::types::DirListing, String> },
    Validated { path: String, check: FolderCheck, canonical: Option<String> },
    /// The folders committed this attempt, each as it was sent (vpath
    /// name, path: the list can have changed since), and the first failure
    /// if one stopped the batch.
    FoldersCommitted { committed: Vec<(String, String)>, error: Option<(String, ApiError)> },
    /// The new admin's token — the main thread rebuilds its client around
    /// it so every later op runs authenticated.
    AdminCreated(Result<String, ApiError>),
    ExtrasCommitted { applied: Vec<(usize, bool)>, error: Option<(String, ApiError)> },
    Iroh(Result<crate::api::types::IrohStatus, ApiError>),
    Progress(Result<ProgressReport, ApiError>),
}

/// The scan widget's three lines: WHAT is happening (the step), HOW FAR
/// (the bar and its percentage, when an estimate exists), and the counts.
#[derive(Debug, Clone, Default, PartialEq)]
struct ScanWidget {
    step: String,
    pct: Option<u32>,
    detail: String,
}

/// What one poll learned across BOTH scan endpoints: the file scan while
/// it runs, then whichever enrichment pass (waveforms, album art, …) is
/// working, then done.
#[derive(Debug, Clone)]
pub(crate) enum ProgressReport {
    Files(Vec<crate::api::types::ScanProgressRow>),
    Enrichment { pass: String, attempted: u64, total: Option<u64>, more: bool },
    Idle,
}

/// Everything an op needs to run away from the UI state. Snapshotted at
/// dispatch time — the worker never sees the Wizard.
pub(crate) enum Job {
    Plain(Op),
    /// The new folders, each (vpath name, path).
    Folders(Vec<(String, String)>),
    Admin { username: String, password: String, vpaths: Vec<String> },
    Extras(Vec<(usize, &'static str, bool)>),
}

/// The worker thread: one op at a time, results back over the channel. The
/// picker runs here too, so the UI stays live while a dialog is open.
pub(crate) fn spawn_worker() -> (Sender<(Arc<Client>, Job)>, Receiver<Done>) {
    let (job_tx, job_rx) = std::sync::mpsc::channel::<(Arc<Client>, Job)>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<Done>();
    std::thread::spawn(move || {
        while let Ok((client, job)) = job_rx.recv() {
            let done = match job {
                Job::Plain(Op::Ping) => Done::Ping(client.ping().map(|_| {
                    client
                        .admin_directories()
                        .map(|dirs| dirs.into_iter().map(|(name, d)| (name, d.root)).collect())
                })),
                Job::Plain(Op::PickNative) => Done::Picked(picker::pick_folder()),
                Job::Plain(Op::OpenBrowser(path)) | Job::Plain(Op::BrowseTo(path)) => {
                    Done::Browsed(local_list(&path))
                }
                Job::Plain(Op::Complete(dir)) => {
                    let listing = local_list(&dir);
                    Done::Completed { dir, listing }
                }
                Job::Plain(Op::Validate(path)) => {
                    let (check, canonical) = validate_path(&path);
                    Done::Validated { path, check, canonical }
                }
                Job::Plain(Op::LoadDone) => Done::Iroh(client.admin_iroh()),
                Job::Plain(Op::PollProgress) => {
                    // The file scan first; once it drains, the enrichment
                    // passes carry the story until everything is idle.
                    Done::Progress(client.scan_progress().and_then(|rows| {
                        if !rows.is_empty() {
                            return Ok(ProgressReport::Files(rows));
                        }
                        let status = client.scan_status()?;
                        let active: Vec<_> = status
                            .enrichment
                            .iter()
                            .filter(|p| p.state == "running" || p.state == "queued")
                            .collect();
                        Ok(match active.iter().find(|p| p.state == "running").or(active.first())
                        {
                            Some(p) => ProgressReport::Enrichment {
                                pass: p.pass.clone(),
                                attempted: p.progress.as_ref().map_or(0, |x| x.attempted),
                                total: p.progress.as_ref().and_then(|x| x.total),
                                more: active.len() > 1,
                            },
                            None => ProgressReport::Idle,
                        })
                    }))
                }
                // These three carry snapshots instead.
                Job::Plain(Op::CommitFolders | Op::CreateAdmin | Op::CommitExtras) => continue,
                Job::Folders(batch) => {
                    let mut committed = Vec::new();
                    let mut error = None;
                    for (name, path) in batch {
                        match client.admin_add_directory(&path, &name) {
                            Ok(_) => committed.push((name, path)),
                            Err(e) => {
                                error = Some((name, e));
                                break;
                            }
                        }
                    }
                    Done::FoldersCommitted { committed, error }
                }
                Job::Admin { username, password, vpaths } => Done::AdminCreated(
                    client
                        .admin_create_user(&username, &password, &vpaths, true)
                        .and_then(|_| client.login_shared(&username, &password))
                        .map(|resp| resp.token),
                ),
                Job::Extras(batch) => {
                    let mut applied = Vec::new();
                    let mut error = None;
                    for (i, label, on) in batch {
                        let result = match i {
                            0 => client.admin_update_mode(if on { "auto" } else { "notify" }).map(|_| ()),
                            1 => client.admin_discovery_enabled(on).map(|_| ()),
                            2 => client.admin_federation_enabled(on).map(|_| ()),
                            3 => client.admin_auto_boot_audio(on).map(|_| ()),
                            _ => Ok(()),
                        };
                        match result {
                            Ok(()) => applied.push((i, on)),
                            Err(e) => {
                                error = Some((label.to_string(), e));
                                break;
                            }
                        }
                    }
                    Done::ExtrasCommitted { applied, error }
                }
            };
            if done_tx.send(done).is_err() {
                return;
            }
        }
    });
    (job_tx, done_rx)
}

/// How the loop ended.
pub(crate) enum Outcome {
    Quit,
}

pub(crate) struct Wizard {
    client: Arc<Client>,
    pub screen: Screen,
    pub modal: Modal,

    pub folders: Vec<Folder>,
    /// The KEYBOARD cursor — `None` until ↑/↓ is pressed. Mouse users
    /// never need it: every row action is directly clickable, so no row
    /// is highlighted by default.
    pub sel: Option<usize>,
    /// A rename in progress: the row and the draft. Independent of the
    /// keyboard cursor — a mouse rename never selects.
    pub editing: Option<(usize, Input)>,
    /// The name that rename opened with: left as it was, it is no rename
    /// (see [`Wizard::finish_rename`]).
    renamed_from: String,
    /// The libraries the server has, each (vpath name, path), as far as it
    /// has said: its own list, and what it took from this one. More than
    /// the committed rows, since a row can be taken off the list here and
    /// two libraries can be of one folder, which has one row.
    on_server: Vec<(String, String)>,
    /// The server's own list was not read: it answered without it, or not at
    /// all. Or a folder sent since got no good answer, and may be in it all
    /// the same. `on_server` can lack names the server has then, and Continue
    /// asks for the list once more before it sends.
    list_unread: bool,
    /// A Continue waits behind that ask ([`Wizard::send_folders`]).
    send_behind: bool,
    /// A row to scroll into view on the next draw (a fresh add).
    reveal: Option<usize>,
    /// Paths waiting for their local validation to be sent to the worker.
    pending_validate: Vec<String>,
    /// How many of those are with the worker, not answered yet. The folders
    /// go up only once there are none: a check is what finds a new folder
    /// to be one the server has, under another spelling.
    checks_out: usize,

    pub username: Input,
    pub password: Input,
    pub confirm: Input,
    pub field: LoginField,
    /// Continue without an account — the public-mode path.
    pub public: bool,

    /// Extras toggles: automatic updates (on), server audio, discovery.
    pub extras: [bool; 4],
    /// The KEYBOARD cursor over the opt-in cards — `None` until ↑/↓.
    pub extras_sel: Option<usize>,
    /// Which extras already reached the server (a failed batch retries the
    /// rest, and toggling one off after a failure just drops it).
    /// The value last APPLIED per extra — re-continue sends changes only.
    extras_done: [Option<bool>; 4],

    /// Quick Connect ticket, rendered; None while loading or when off.
    pub qr: Option<Vec<String>>,
    /// The same ticket as a real picture, for terminals that draw pixels.
    /// Built alongside `qr` — drawing tries this first and falls back to
    /// the half-block lines, which occupy the identical cell band.
    qr_art: Option<crate::tui::art::Art>,
    /// The terminal's pixel-protocol answer, probed once at startup by the
    /// same machinery that draws the player's covers. Disabled everywhere
    /// a real terminal didn't answer — tests, pipes, expect harnesses.
    graphics: crate::tui::graphics::Graphics,
    /// The wordmark as a picture, built once when the terminal can draw
    /// pixels — see [`logo_art`]. `None` falls back to the figlet.
    logo_art: Option<crate::tui::art::Art>,
    /// A fork of `graphics` for the wordmark: the encode cache holds ONE
    /// picture, and the Done page draws the logo and the code each frame.
    logo_gfx: crate::tui::graphics::Graphics,
    /// The Done page's keyboard cursor over its button list — `None`
    /// until ↑/↓, the kit's selection convention.
    done_sel: Option<usize>,
    /// Index into [`LANGS`] — what the top-left selector shows.
    lang: usize,
    pub qr_note: String,
    /// The scan widget, three lines: the step, the bar, the counts.
    /// `None` until the first scan news.
    scan: Option<ScanWidget>,

    /// The Done screen doubles as the `mstream-player qr` page. Standalone
    /// it drops the wizard chrome: no step counter, no scan-progress
    /// polling, a "Quick Connect" heading, and Close instead of Finish.
    standalone: bool,

    /// One line of status under the card: (text, is_error). The drawing
    /// reads [`Wizard::said`], which has the folders' warning in it too.
    pub note: Option<(String, bool)>,
    /// The folder whose check last found something wrong, by its path. What
    /// is wrong is the row's to say ([`Wizard::warning`]).
    warned: Option<String>,
    busy: Option<String>,
    queued: Option<Op>,
    /// The op that is running on the worker; further queues wait
    /// (completions supersede each other instead).
    sent: Option<Op>,
    pending_complete: Option<String>,
    /// The system's folder dialog is wanted, so where there is none the
    /// folder browser stands in for it. Not once it was called off, by Esc,
    /// a path typed or a Continue, though the word that there is none is
    /// still to come ([`Wizard::stop_browsing`]).
    dialog_wanted: bool,
    /// The folder browser is wanted: a listing asked for opens it, or shows
    /// the next folder in it. Not once it was closed or left for a path
    /// typed, whatever is still to come ([`Wizard::stop_browsing`]).
    browsing: bool,
    /// What came of a folder and could not be read, since a Continue had the
    /// line, or another folder's failure: a change made on its way does not
    /// hold ([`Wizard::overtaken`]), a name typed for one that the server has
    /// is lost, a second spelling is off the list. Said as the folders have
    /// gone through.
    unsaid: Option<String>,
    /// What the folder browser is to show next: the first listing waits here
    /// for a name being typed, for another window and for a button that is
    /// down ([`Wizard::open_browser`]).
    listed: Option<Browse>,
    /// Why this system shows no folder dialog of its own: said as the
    /// browser that stands in for it opens.
    no_picker: Option<String>,
    /// The button is down in the window, where a press is a click only as it
    /// is let go: a browser that opened meanwhile would take it from what was
    /// pressed ([`Wizard::open_browser`]). A terminal's press acts at once,
    /// and never sets this.
    held: bool,
    last_poll: Instant,
    /// Scan reports in a row that said everything is idle; from
    /// [`IDLE_REPORTS`] on the poll backs off, until a commit gives the
    /// server something new to scan.
    idle_polls: u8,

    /// The folders table's first visible row (wheel-scrollable).
    tscroll: usize,
    /// Last frame's selection — a change yanks the view to the selection.
    sel_anchor: Option<usize>,
    /// The kit's interaction surface: click/tip/bar registries, pointer,
    /// tooltip dwell, scrollbar capture and hold-repeat.
    ui: Surface<Act>,
    /// Whether the hand was the pointer's shape last asked for: a shape
    /// is asked for only when it changes.
    hand: bool,
    /// Two clocks behind the brisk wait (`kit::pace`): the single-flight op
    /// the worker is running, and the validations that go out beside it.
    flight: Expecting,
    checks: Expecting,
    /// Whether anything happened since the last frame — input, an answer, a
    /// held arrow's step — and when it was drawn. Nothing on the wizard's
    /// screens moves on its own but a ripening tooltip, so with `gate` on a
    /// pass with nothing new skips the draw (performance audit #102). Only
    /// the terminal's loop sets `gate`: a window draws every frame it is
    /// asked for.
    dirty: bool,
    drawn: Instant,
    gate: bool,
}

impl Wizard {
    fn new(client: Client) -> Self {
        Wizard {
            client: Arc::new(client),
            screen: Screen::Folders,
            modal: Modal::None,
            folders: Vec::new(),
            sel: None,
            reveal: None,
            pending_validate: Vec::new(),
            checks_out: 0,
            editing: None,
            renamed_from: String::new(),
            on_server: Vec::new(),
            list_unread: false,
            send_behind: false,
            username: Input::default(),
            password: Input::default(),
            confirm: Input::default(),
            field: LoginField::Username,
            public: false,
            extras: [true, false, false, false],
            extras_sel: None,
            extras_done: [None; 4],
            qr: None,
            qr_art: None,
            graphics: crate::tui::graphics::Graphics::disabled(),
            logo_art: None,
            logo_gfx: crate::tui::graphics::Graphics::disabled(),
            done_sel: None,
            lang: 0,
            qr_note: String::new(),
            scan: None,
            standalone: false,
            note: None,
            warned: None,
            busy: None,
            queued: None,
            sent: None,
            pending_complete: None,
            dialog_wanted: false,
            browsing: false,
            unsaid: None,
            listed: None,
            no_picker: None,
            held: false,
            last_poll: Instant::now(),
            idle_polls: 0,
            tscroll: 0,
            sel_anchor: None,
            ui: Surface::new(),
            hand: false,
            flight: Expecting::default(),
            checks: Expecting::default(),
            dirty: true,
            drawn: Instant::now(),
            gate: false,
        }
    }

    /// What is asked for takes the place of what waits, a Continue behind
    /// its own ask for the server's list included.
    fn queue(&mut self, op: Op, busy: impl Into<String>) {
        self.queued = Some(op);
        self.busy = Some(busy.into());
        self.send_behind = false;
    }

    /// Whether Continue has something to do: folders to send or to go on
    /// with, or the server's own list, unread, to ask for once more.
    fn can_continue(&self) -> bool {
        !self.folders.is_empty() || self.list_unread
    }

    /// Continue: the folders go up. With the server's own list unread it is
    /// asked for once more, and they go behind the answer, whatever that
    /// is: a new folder takes no name the server has where it can be known,
    /// and a list that is refused for good is no dead end. With no folder
    /// here the list is all that is asked for.
    fn send_folders(&mut self) {
        let ask = self.list_unread;
        let busy = if self.folders.is_empty() { t!("busy.reaching") } else { t!("busy.committing_folders") };
        self.queue(if ask { Op::Ping } else { Op::CommitFolders }, busy);
        self.send_behind = ask;
    }

    /// Takes back an op that still waits behind the one that is out, its
    /// busy note with it, when `which` says it is no longer wanted. Of the
    /// Folders screen these can wait a while: the first answer is slow on a
    /// busy server, and the screen can be used before it comes. The login
    /// waits behind a look at the scan. A Continue that has the server's
    /// list asked for first waits behind that ask, sent or not.
    fn withdraw(&mut self, which: fn(&Op) -> bool) {
        if self.send_behind && which(&Op::CommitFolders) {
            self.send_behind = false;
            self.busy = None;
            if self.queued == Some(Op::Ping) {
                self.queued = None;
            }
        }
        if self.queued.as_ref().is_some_and(which) {
            self.queued = None;
            self.busy = None;
        }
    }

    /// The status line's words under anything busy, and whether they are
    /// gold: the note, else the warning about a folder. A note is an answer
    /// to something done here, and a check that lands after it does not take
    /// its place.
    fn said(&self) -> Option<(String, bool)> {
        self.note.clone().or_else(|| self.warning().map(|words| (words, true)))
    }

    /// What is wrong with the folder whose check last found something, on
    /// the page that has its row. Made from the row as it is now, so it goes
    /// with the row, and says the name the row has.
    fn warning(&self) -> Option<String> {
        let path = self.warned.as_ref().filter(|_| self.screen == Screen::Folders)?;
        let folder = self.folders.iter().find(|f| f.path == *path)?;
        let name = &folder.name;
        match folder.check {
            FolderCheck::Missing => Some(format!("{name}: not found on this machine — the server has final say at commit")),
            FolderCheck::NotADir => Some(format!("{name}: that is a file, not a folder")),
            FolderCheck::Unreadable => Some(format!("{name}: no permission to read it")),
            FolderCheck::Ok | FolderCheck::Pending => folder
                .nested_in
                .is_some()
                .then(|| format!("{name} is inside another chosen folder — it would be scanned twice")),
        }
    }

    /// Asks for a folder's listing, for the folder browser.
    fn browse(&mut self, op: Op) {
        self.queue(op, t!("busy.listing"));
        self.browsing = true;
    }

    /// The folder browser is wanted no more, nor the system's dialog that it
    /// stands in for. An ask for either that waits is taken back, and what
    /// one that is out brings is let go when it comes: on a slow disk a
    /// listing opened the browser again after Esc. A folder picked in a
    /// dialog that did come up is added all the same.
    fn stop_browsing(&mut self) {
        self.dialog_wanted = false;
        self.browsing = false;
        self.listed = None;
        self.no_picker = None;
        self.withdraw(|op| matches!(op, Op::PickNative | Op::OpenBrowser(_) | Op::BrowseTo(_)));
    }

    /// Shows the folder browser what was listed for it. The first listing
    /// opens it, and waits while a name is typed or another window is up:
    /// over the open field the rest of the word was the browser's keys, and
    /// an `a` among them adds the folder it shows. It waits for a button that
    /// is down as well: a press on Continue ends the name, and is its click
    /// only as the button comes up, with the browser in its place by then.
    /// Asked before every frame, so it opens as that is done with.
    fn open_browser(&mut self) {
        if self.held {
            return;
        }
        if self.editing.is_some() || !matches!(self.modal, Modal::None | Modal::Browser(_)) {
            return;
        }
        let Some(browse) = self.listed.take() else { return };
        if let Some(why) = self.no_picker.take() {
            self.note = Some((t!("note.no_picker", why = why).to_string(), false));
        }
        self.modal = Modal::Browser(browse);
        self.dirty = true;
    }

    // ── Folder naming rules ─────────────────────────────────────────────────

    /// A row for a folder picked or typed. One the server has, taken off the
    /// list and added again, is the server's row as before: under a name of
    /// its own it would be a second library of the same folder.
    fn add_folder(&mut self, path: String) {
        if self.folders.iter().any(|f| f.path == path) {
            self.note = Some((t!("note.folder_dup").to_string(), false));
            return;
        }
        let servers = self.on_server.iter().find(|(_, at)| *at == path).map(|(name, _)| name.clone());
        let committed = servers.is_some();
        self.folders.push(Folder {
            name: servers.unwrap_or_default(),
            path: path.clone(),
            named_by_user: committed,
            committed,
            check: FolderCheck::Pending,
            canonical: None,
            nested_in: None,
        });
        self.pending_validate.push(path);
        self.reveal = Some(self.folders.len() - 1);
        self.note = None;
        sync_names(&mut self.folders, &self.on_server);
    }

    /// Rows for the folders the server ALREADY has, from the boot-time
    /// ping, or from its answer to Continue. They arrive committed
    /// (Continue skips them, [X] points at the admin panel, and a rename is
    /// told that the name stays) and user-named (resyncs never touch a server
    /// name), and their names join the dedup set so a new folder can never
    /// re-derive a vpath the server would reject as a duplicate.
    ///
    /// Either answer can find the list changed since it was asked for. A
    /// row of this list never keeps a server's folder out of it: at the
    /// same path it becomes the server's row, under the server's name, and
    /// a name it has only from [`sync_names`] it gives up, which is sorted
    /// out below before anything is sent. The names are kept apart from the
    /// rows as well ([`Wizard::on_server`]): one without a row is taken all
    /// the same.
    fn seed_folders(&mut self, existing: Vec<(String, String)>) {
        for (name, path) in existing {
            if !self.on_server.iter().any(|(known, _)| *known == name) {
                self.on_server.push((name.clone(), path.clone()));
            }
            if let Some(i) = self.folders.iter().position(|f| f.path == path) {
                let row = &mut self.folders[i];
                if !row.committed {
                    row.name = name;
                    row.named_by_user = true;
                    row.committed = true;
                }
                continue;
            }
            if self.folders.iter().any(|f| f.committed && f.name == name) {
                continue;
            }
            self.folders.push(Folder {
                name,
                path: path.clone(),
                named_by_user: true,
                committed: true,
                check: FolderCheck::Pending,
                canonical: None,
                nested_in: None,
            });
            self.pending_validate.push(path);
        }
        sync_names(&mut self.folders, &self.on_server);
    }

    /// What was done to one of the folders in `committed`, each (name, path)
    /// as it was sent, while they were on their way, and does not hold: one
    /// taken off the list is on the server all the same, one renamed has the
    /// name it was sent by. In words that name it, since the screen has gone
    /// on from its row by then; the first taken off, else the first renamed.
    /// A name that only followed the list is nobody's loss.
    fn overtaken(&self, committed: &[(String, String)]) -> Option<String> {
        let mut renamed = None;
        for (name, path) in committed {
            match self.folders.iter().find(|f| f.path == *path) {
                None => return Some(t!("note.committed_remove", name = name).to_string()),
                Some(row) if row.named_by_user && row.name != *name => {
                    renamed = renamed.or_else(|| Some(t!("note.committed_renamed", name = name).to_string()));
                }
                Some(_) => {}
            }
        }
        renamed
    }

    /// Recompute which folders sit INSIDE another chosen folder, from
    /// canonical paths — run whenever a validation lands or a row goes.
    fn recheck_nesting(&mut self) {
        let canon: Vec<Option<String>> = self.folders.iter().map(|f| f.canonical.clone()).collect();
        for i in 0..self.folders.len() {
            let mut nested = None;
            if let Some(ci) = &canon[i] {
                for (j, cj) in canon.iter().enumerate() {
                    if i != j {
                        if let Some(cj) = cj {
                            if is_under(ci, cj) {
                                nested = Some(self.folders[j].path.clone());
                                break;
                            }
                        }
                    }
                }
            }
            self.folders[i].nested_in = nested;
        }
    }

    fn remove_at(&mut self, i: usize) {
        if i >= self.folders.len() {
            return;
        }
        let removed = self.folders.remove(i);
        if removed.committed {
            self.note = Some((
                t!("note.committed_remove", name = removed.name).to_string(),
                false,
            ));
        }
        // The keyboard cursor, an in-progress rename and the row to scroll
        // to follow the shift.
        self.sel = match self.sel {
            _ if self.folders.is_empty() => None,
            Some(s) if s > i => Some(s - 1),
            Some(s) => Some(s.min(self.folders.len() - 1)),
            None => None,
        };
        self.editing = match self.editing.take() {
            Some((row, _)) if row == i => None,
            Some((row, draft)) if row > i => Some((row - 1, draft)),
            other => other,
        };
        self.reveal = match self.reveal {
            Some(row) if row == i => None,
            Some(row) if row > i => Some(row - 1),
            other => other,
        };
        sync_names(&mut self.folders, &self.on_server);
        self.recheck_nesting();
    }

    // ── Screen-level input ──────────────────────────────────────────────────

    fn act(&mut self, act: Act) -> Option<Outcome> {
        match act {
            // The login is on its way: the server makes it whatever is
            // pressed here, and its answer goes on to Done. Gone back or
            // public meanwhile, that answer would take the screen and the
            // choice away again; and a second Create would be sent where
            // the first one's answer is that it failed.
            Act::CreateAdmin | Act::BackToExtras | Act::SkipLogin | Act::SkipConfirm
                if self.sent == Some(Op::CreateAdmin) => {}
            Act::RenameFolder(i) => {
                // Clicking the chip that's already being edited must not
                // clobber the draft.
                if self.editing.as_ref().is_some_and(|(row, _)| *row == i) {
                    return None;
                }
                self.finish_rename();
                if let Some(folder) = self.folders.get(i) {
                    if folder.committed {
                        self.note = Some((
                            t!("note.committed_rename").to_string(),
                            false,
                        ));
                    } else {
                        self.renamed_from = folder.name.clone();
                        self.editing = Some((i, Input::new(folder.name.clone())));
                        self.withdraw(|op| *op == Op::CommitFolders);
                    }
                }
            }
            Act::BrowseNative => {
                // Wanted, also where the ask for one that was called off is
                // still out. But one dialog at a time: a second press asked
                // for another, which came up as the first was put away.
                self.dialog_wanted = true;
                if self.sent != Some(Op::PickNative) {
                    self.queue(Op::PickNative, "opening the folder picker…");
                }
            }
            Act::TypePath => {
                self.withdraw(Op::is_of_the_folders);
                self.stop_browsing();
                self.modal = Modal::PathEntry(PathDraft::default());
                self.refresh_completion();
            }
            Act::RemoveFolder => {
                if let Some(s) = self.sel {
                    self.withdraw(|op| *op == Op::CommitFolders);
                    self.remove_at(s);
                }
            }
            Act::RemoveAt(i) => {
                self.withdraw(|op| *op == Op::CommitFolders);
                self.remove_at(i);
            }
            Act::ContinueFolders => {
                self.finish_rename();
                if self.can_continue() {
                    // On to the next page: no browser is waited for here.
                    self.stop_browsing();
                    self.send_folders();
                } else {
                    self.note = Some((t!("note.need_folder").to_string(), true));
                }
            }
            Act::Focus(field) => self.field = field,
            Act::CreateAdmin => match self.login_problem() {
                Some(problem) => self.note = Some((problem.to_string(), true)),
                None => self.queue(Op::CreateAdmin, t!("busy.creating_login")),
            },
            Act::BackToFolders => {
                // Back to add or adjust folders. Already-committed rows
                // stay put on the server; Continue re-commits only the
                // NEW ones (the batch filters on `committed`), and the
                // server queues its scan per added directory as always.
                self.screen = Screen::Folders;
                self.note = None;
            }
            Act::SkipLogin => {
                // Taken back as the question opens: gone to the server under
                // it, a login would be made while its answer is no.
                self.withdraw(|op| *op == Op::CreateAdmin);
                self.modal = Modal::SkipWarning;
            }
            Act::SkipCancel => self.modal = Modal::None,
            Act::SkipConfirm => {
                self.modal = Modal::None;
                self.public = true;
                self.note = None;
                self.screen = Screen::Done;
                self.queue(Op::LoadDone, t!("busy.fetching_qc"));
            }
            Act::Toggle(i) => {
                if let Some(on) = self.extras.get_mut(i) {
                    *on = !*on;
                }
            }
            Act::BackToExtras => {
                self.withdraw(|op| *op == Op::CreateAdmin);
                self.screen = Screen::Extras;
                self.note = None;
            }
            Act::ContinueExtras => self.queue(Op::CommitExtras, t!("busy.saving_extras")),
            Act::TableScroll(delta) => {
                self.tscroll = if delta < 0 {
                    self.tscroll.saturating_sub(1)
                } else {
                    self.tscroll.saturating_add(1)
                };
            }
            Act::PathCancel => self.modal = Modal::None,
            Act::TableScrollTo(pos) => self.tscroll = pos,
            Act::PathScrollTo(pos) => {
                if let Modal::PathEntry(draft) = &mut self.modal {
                    draft.scroll = pos;
                }
            }
            Act::PathScroll(delta) => {
                if let Modal::PathEntry(draft) = &mut self.modal {
                    draft.scroll = if delta < 0 {
                        draft.scroll.saturating_sub(1)
                    } else {
                        draft.scroll.saturating_add(1)
                    };
                }
            }
            Act::BrowseRow(i) => {
                if let Modal::Browser(b) = &mut self.modal {
                    b.sel = i.min(b.dirs.len().saturating_sub(1));
                }
            }
            Act::BrowseEnter => {
                if let Modal::Browser(b) = &self.modal {
                    if let Some(dir) = b.dirs.get(b.sel) {
                        let to = join_server_path(&b.path, dir);
                        self.browse(Op::BrowseTo(to));
                    }
                }
            }
            Act::BrowseUp => {
                if let Modal::Browser(b) = &self.modal {
                    if let Some(parent) = parent_server_path(&b.path) {
                        self.browse(Op::BrowseTo(parent));
                    }
                }
            }
            Act::BrowseAdd => {
                if let Modal::Browser(b) = &self.modal {
                    let path = b.path.clone();
                    self.modal = Modal::None;
                    self.stop_browsing();
                    self.add_folder(path);
                }
            }
            Act::BrowseCancel => {
                self.modal = Modal::None;
                self.stop_browsing();
            }
            Act::PathSuggest(i) => self.accept_suggestion(i),
            Act::OpenAppStore => self.open_link(&t!("done.label_appstore"), APP_STORE_URL),
            Act::OpenPlayStore => self.open_link(&t!("done.label_play"), PLAY_STORE_URL),
            Act::OpenAdmin => {
                let url = format!("{}/admin", self.client.server().trim_end_matches('/'));
                let label = t!("done.label_admin").to_string();
                self.open_link(&label, &url);
            }
            Act::OpenLanguage => self.modal = Modal::Language(self.lang),
            Act::SetLanguage(i) => self.set_language(i),
            Act::Finish => return Some(Outcome::Quit),
        }
        None
    }

    /// Whether the Done page lays out as two columns. CAPABILITY decides
    /// — a terminal that draws pixels gets the columns from the very
    /// first frame (wordmark up, right column complete) and the code
    /// pops into its slot when the ticket arrives. Deciding on the data
    /// instead painted one stacked, unstyled frame and then reflowed the
    /// whole page a beat later. The fixed-size half-block fallback keeps
    /// the stacked layout — it cannot fit a half column. No
    /// ground-ownership gate: unlike the logo, the code's picture
    /// carries its own white quiet zone and is correct on any
    /// background. A window's host draws pixels too, though it answers
    /// no protocol: its pictures are textures over the grid, not escapes
    /// in it (the GUI's covers decide the same way, `gui::cover`).
    fn done_two_column(&self) -> bool {
        self.graphics.protocol().is_some() || self.graphics.is_hosted()
    }

    /// Take the surface the pictures draw on: the terminal's probed
    /// answer, or a window's host. One that can draw them gets the
    /// wordmark too, flattened onto the theme's ground (the window paints
    /// that same ground behind every cell), and a fork of its own for it,
    /// which keeps the host.
    pub(crate) fn adopt_graphics(&mut self, graphics: crate::tui::graphics::Graphics) {
        self.graphics = graphics;
        if self.graphics.protocol().is_some() || self.graphics.is_hosted() {
            self.logo_art = theme::th().ground_rgb.and_then(logo_art);
            self.logo_gfx = self.graphics.fork();
        }
    }

    /// Switch the wizard's language. Everything re-renders through t!()
    /// next frame; every language but English is machine-translated and
    /// says so — in its own words — the moment it is chosen.
    fn set_language(&mut self, i: usize) {
        let Some((code, _)) = LANGS.get(i) else { return };
        rust_i18n::set_locale(code);
        self.lang = i;
        self.modal = Modal::None;
        self.note =
            (*code != "en").then(|| (t!("lang.machine_note").to_string(), false));
    }

    /// Open a store page in the browser; headless (or under the test
    /// seam), the note carries the URL so it can be copied instead.
    fn open_link(&mut self, label: &str, url: &str) {
        self.note = Some(if open_url(url) {
            (t!("note.link_opened", label = label).to_string(), false)
        } else {
            (t!("note.link_headless", label = label, url = url).to_string(), false)
        });
    }

    /// Queue a listing for the dir-part of the draft, if it changed.
    fn refresh_completion(&mut self) {
        if let Modal::PathEntry(draft) = &mut self.modal {
            draft.sel = None;
            draft.sel_anchor = None;
            draft.scroll = 0;
            // An empty input suggests nothing: listing a default dir here
            // made bare Tab fill in entries of the home — the completion
            // starts once there is something to complete.
            if draft.text.value().is_empty() {
                draft.listed_for.clear();
                draft.listed_path.clear();
                draft.entries.clear();
                draft.error = None;
                return;
            }
            // A leading `~` expands to the local home the moment it is
            // typed and doubled separators collapse — the tidy the torrent
            // picker shares (`tidy_path_input`).
            if let Some(tidied) = tidy_path_input(&draft.text) {
                draft.text = tidied;
            }
            let (dir, _) = split_input(draft.text.value());
            // Bare text (no separator yet) completes against the home.
            let dir = if dir == "~" {
                match local_home() {
                    Some(home) => format!("{}/", home.trim_end_matches(['/', '\\'])),
                    None => return,
                }
            } else {
                dir
            };
            if dir != draft.listed_for {
                draft.listed_for = dir.clone();
                draft.entries.clear();
                draft.error = None;
                // Quiet: no busy note for something that follows every
                // keystroke. And never in the place of an op that waits.
                match self.queued {
                    None | Some(Op::Complete(_)) => self.queued = Some(Op::Complete(dir)),
                    Some(_) => self.pending_complete = Some(dir),
                }
            }
        }
    }

    /// Take suggestion `i` as the next path segment and keep typing inside
    /// it — the accepted text becomes the server-resolved absolute path, so
    /// a first completion turns "Mus" into a real /home/... path.
    fn accept_suggestion(&mut self, i: usize) {
        if let Modal::PathEntry(draft) = &mut self.modal {
            let picked = match draft.suggestion(i) {
                Some(entry) => entry.to_string(),
                None => return,
            };
            let base = if draft.listed_path.is_empty() {
                split_input(draft.text.value()).0
            } else {
                draft.listed_path.clone()
            };
            let joined = join_server_path(&base, &picked);
            let sep = if joined.contains('\\') { '\\' } else { '/' };
            draft.text = Input::new(format!("{joined}{sep}"));
            self.refresh_completion();
        }
    }

    /// Ends a rename, the name kept. A row can become the server's while
    /// its name is being typed: the field stays, or the rest of the word
    /// would be the screen's keys, and what is in it goes nowhere, which is
    /// said. A name left as it was is not the user's: taken for that, `media`
    /// stood though the server had one, whose answer came later.
    fn finish_rename(&mut self) {
        if let Some((row, draft)) = self.editing.take() {
            if let Some(folder) = self.folders.get_mut(row) {
                let clean = sanitize_name(draft.value());
                if folder.committed {
                    self.note = Some((t!("note.committed_rename").to_string(), false));
                    // Where Continue ends it that line is under the busy
                    // words at once, and the next answer clears it. A name
                    // that is the server's too is not lost.
                    if !clean.is_empty() && clean != self.renamed_from && clean != folder.name {
                        self.unsaid = Some(t!("note.committed_renamed", name = folder.name).to_string());
                    }
                } else if !clean.is_empty() && clean != self.renamed_from {
                    folder.name = clean;
                    folder.named_by_user = true;
                }
            }
            sync_names(&mut self.folders, &self.on_server);
        }
    }

    fn login_problem(&self) -> Option<String> {
        if self.username.value().trim().is_empty() {
            return Some(t!("login_problem.username").to_string());
        }
        if self.password.value().is_empty() {
            return Some(t!("login_problem.password").to_string());
        }
        if self.password.value() != self.confirm.value() {
            return Some(t!("login_problem.mismatch").to_string());
        }
        None
    }

    // ── Server calls ────────────────────────────────────────────────────────
    //
    // Every op runs on the worker thread (below) — the loop stays live, keys
    // keep landing, and a slow server (or an open picker dialog) can never
    // freeze the UI. The first cut ran ops synchronously between draws and a
    // boot-busy server blocked the loop for eight seconds; the buffered
    // keystrokes then replayed into the wrong screens.

    /// Whether the scan progress is due to be asked again: past the first
    /// screen (folders commit on its Continue), never on the standalone QR
    /// page, never on top of a call — every [`PROGRESS_EVERY`] while the
    /// server has news, every [`PROGRESS_IDLE_EVERY`] once it has said
    /// twice that it has none.
    fn poll_due(&self) -> bool {
        let every = if self.idle_polls >= IDLE_REPORTS { PROGRESS_IDLE_EVERY } else { PROGRESS_EVERY };
        self.screen != Screen::Folders
            && !self.standalone
            && self.queued.is_none()
            && self.sent.is_none()
            && self.last_poll.elapsed() >= every
    }

    /// The libraries the login is made for: the rows' and the server's, each
    /// once. A library without a row (taken off the list here, or the second
    /// of one folder) is on the server all the same, and an admin made
    /// without it would not see it.
    fn vpaths(&self) -> Vec<String> {
        let mut vpaths: Vec<String> = self.folders.iter().map(|f| f.name.clone()).collect();
        for (name, _) in &self.on_server {
            if !vpaths.contains(name) {
                vpaths.push(name.clone());
            }
        }
        vpaths
    }

    /// Hand the queued op to the worker. Ops are single-flight: while one is
    /// in flight the UI shows its busy note and further queues are ignored
    /// (completion listings replace instead — typing outruns the network).
    pub(crate) fn dispatch_queued(&mut self, to_worker: &Sender<(Arc<Client>, Job)>) {
        for path in self.pending_validate.drain(..) {
            if to_worker.send((self.client.clone(), Job::Plain(Op::Validate(path)))).is_ok() {
                self.checks_out += 1;
            }
        }
        if self.sent.is_some() {
            // A newer completion wish supersedes a stale one; anything else
            // waits its turn behind the running op.
            match self.queued.take() {
                Some(Op::Complete(dir)) => self.pending_complete = Some(dir),
                other => self.queued = other,
            }
            return;
        }
        // The folders wait for the checks: the worker does those first as it
        // is, so this takes no longer.
        if self.checks_out > 0 && self.queued == Some(Op::CommitFolders) {
            return;
        }
        let Some(op) = self.queued.take() else { return };
        self.sent = Some(op.clone());
        // Snapshot whatever the op needs — the worker never sees the Wizard.
        let job = match op {
            Op::CommitFolders => Job::Folders(
                self.folders.iter().filter(|f| !f.committed).map(|f| (f.name.clone(), f.path.clone())).collect(),
            ),
            Op::CreateAdmin => Job::Admin {
                username: self.username.value().to_string(),
                password: self.password.value().to_string(),
                vpaths: self.vpaths(),
            },
            Op::CommitExtras => Job::Extras(
                [(0usize, "updates"), (1, "discovery"), (2, "federation"), (3, "server audio")]
                    .into_iter()
                    .filter(|(i, _)| self.extras_done[*i] != Some(self.extras[*i]))
                    .map(|(i, label)| (i, label, self.extras[i]))
                    .collect(),
            ),
            other => Job::Plain(other),
        };
        if to_worker.send((self.client.clone(), job)).is_err() {
            self.sent = None;
            self.note = Some((t!("note.worker_gone").to_string(), true));
        }
    }

    /// Fold one worker result back into the state.
    fn apply(&mut self, done: Done) {
        // A folder's check is sent beside the single-flight op, so it says
        // nothing of whether that one is done.
        if matches!(done, Done::Validated { .. }) {
            self.checks_out = self.checks_out.saturating_sub(1);
        } else {
            self.sent = None;
            // One list answers a Continue pressed twice: asked again, its
            // answer took away what was said to the first.
            if matches!(done, Done::Ping(Ok(_))) && self.queued == Some(Op::Ping) {
                self.queued = None;
            }
            // An op already waiting (a Continue pressed before the boot
            // ping answered) goes next, its busy note still up. The listing
            // the typing asked for, which has none, waits behind it.
            if matches!(self.queued, None | Some(Op::Complete(_))) {
                self.busy = None;
            }
            if self.queued.is_none() {
                self.queued = self.pending_complete.take().map(Op::Complete);
            }
        }
        match done {
            Done::Ping(Ok(list)) => {
                self.note = None;
                self.list_unread = list.is_err();
                // A name typed for a folder that the server has is lost as
                // its row becomes the server's. That is said in the end, by
                // the server's name: a Continue that waits has the line.
                for (name, path) in list.iter().flatten() {
                    let typed_over = |f: &Folder| !f.committed && f.named_by_user && f.path == *path && f.name != *name;
                    if self.unsaid.is_none() && self.folders.iter().any(typed_over) {
                        self.unsaid = Some(t!("note.committed_renamed", name = name).to_string());
                    }
                }
                match list {
                    Ok(existing) => self.seed_folders(existing),
                    Err(_) => {
                        let words = t!("note.list_unread", button = t!("folders.continue_disabled"));
                        self.note = Some((words.to_string(), true));
                    }
                }
                if std::mem::take(&mut self.send_behind) {
                    // A server with no folder either has nothing to go on
                    // with; unread once more, that is what is said.
                    if !self.folders.is_empty() {
                        self.queue(Op::CommitFolders, t!("busy.committing_folders"));
                    } else if !self.list_unread {
                        self.note = Some((t!("note.need_folder").to_string(), true));
                    }
                } else if self.queued == Some(Op::CommitFolders) {
                    // Pressed before this first answer: unread, the list is
                    // asked for again before the folders go.
                    self.send_folders();
                }
            }
            Done::Ping(Err(e)) => {
                // What the server has is as unknown as where its list alone
                // failed: taken for nothing, a new folder goes up as `media`,
                // which it may have, and is refused at every press. One that
                // is set up already has nothing more to say here.
                self.list_unread = !matches!(e, ApiError::Unauthorized);
                // What was asked for meanwhile can't go on past this, and
                // its own failure would be written over what is said here.
                self.withdraw(Op::is_of_the_folders);
                // 401 here means accounts exist — and the wizard is ONE-TIME
                // onboarding by design: everything it does post-setup
                // belongs to the admin panel. Say that, instead of the old
                // behavior of reporting a 401 as "could not reach the
                // server" and sending people chasing network ghosts.
                if matches!(e, ApiError::Unauthorized) {
                    self.note = Some((
                        "this server is already set up — add folders, users and settings from the admin panel (the wizard runs once, for new installs)".to_string(),
                        true,
                    ));
                } else {
                    self.fail("could not reach the server", e);
                }
            }
            Done::Picked(picker::Pick::Folder(path)) => {
                self.add_folder(path.display().to_string());
            }
            // A file answer belongs to the GUI's torrent picker, never to
            // a folder dialog; matched so the enum stays exhaustive.
            Done::Picked(picker::Pick::Cancelled | picker::Pick::File(_)) => {}
            // Called off by now, or left for something else: no browser is
            // waited for in the dialog's place, and none is spoken of.
            Done::Picked(picker::Pick::Unavailable(_)) if !self.dialog_wanted => {}
            Done::Picked(picker::Pick::Unavailable(why)) => {
                // The browser stands in for the dialog, unless something
                // else was asked for while that was being tried: a Continue
                // that waits goes, a path is typed instead, and a browser
                // that is up stays where it is. The words say that the
                // browser opens, so they are said as it does. A listing the
                // typing asked for is nothing to wait for.
                let instead = matches!(self.modal, Modal::PathEntry(_) | Modal::Browser(_));
                if !instead && matches!(self.queued, None | Some(Op::Complete(_))) {
                    self.no_picker = Some(why);
                    let start = local_home().unwrap_or_else(|| "/".to_string());
                    self.browse(Op::OpenBrowser(start));
                }
            }
            // Nobody waits for it now; a refusal is no news then either.
            Done::Browsed(_) if !self.browsing => {}
            Done::Browsed(Ok(listing)) => {
                self.listed = Some(Browse {
                    path: listing.path,
                    dirs: listing.directories.into_iter().map(|d| d.name).collect(),
                    sel: 0,
                });
                self.open_browser();
            }
            Done::Browsed(Err(e)) => {
                self.note = Some((t!("note.browse_failed", err = e).to_string(), true));
            }
            Done::Completed { dir, listing } => {
                // The user may have typed on: only install the result if it
                // still answers the draft's current dir-part. Mid-typing
                // dirs are bogus half the time, so their failures stay
                // quiet — but a failure for the CURRENT dir is said in the
                // modal (silent emptiness reads as "no autocomplete").
                if let Modal::PathEntry(draft) = &mut self.modal {
                    if draft.listed_for == dir {
                        match listing {
                            Ok(listing) => {
                                draft.error = None;
                                draft.listed_path = listing.path;
                                draft.entries =
                                    listing.directories.into_iter().map(|d| d.name).collect();
                            }
                            Err(e) => {
                                draft.entries.clear();
                                let shown = if dir.is_empty() { "that folder" } else { &dir };
                                draft.error = Some(format!("could not list {shown}: {e}"));
                            }
                        }
                    }
                }
            }
            Done::Validated { path, check, canonical } => {
                let Some(i) = self.folders.iter().position(|f| f.path == path) else {
                    return; // the row went away while the stat ran
                };
                // Another spelling of a folder already chosen (trailing
                // slash, symlink, case): drop the newcomer, say why. A row
                // the server has stays, whichever was checked first.
                if let Some(c) = &canonical {
                    if let Some(j) = self
                        .folders
                        .iter()
                        .position(|f| f.canonical.as_deref() == Some(c.as_str()))
                    {
                        if j != i {
                            let (gone, kept) = if self.folders[i].committed && !self.folders[j].committed {
                                self.folders[i].check = check;
                                self.folders[i].canonical = canonical;
                                (j, i)
                            } else {
                                (i, j)
                            };
                            let path = self.folders[gone].path.clone();
                            let (servers, before) = (self.folders[gone].committed, self.note.clone());
                            // A name being typed in the row that goes is
                            // typed on in the one that stays, brought into
                            // view for it: with its field gone the rest of
                            // the word would be the screen's keys, and a
                            // `q` quits.
                            if let Some((row, _)) = &mut self.editing
                                && *row == gone
                            {
                                *row = kept;
                                self.reveal = Some(kept);
                            }
                            // So does the arrow keys' mark: in its place is
                            // another folder then, which `r` would take off
                            // the list.
                            if self.sel == Some(gone) {
                                self.sel = Some(kept);
                            }
                            self.remove_at(gone);
                            // The server's own, two libraries of one folder,
                            // which has one row here: nothing was removed.
                            if servers {
                                self.note = before;
                                return;
                            }
                            // Named as it is now: alone in the list again,
                            // the folder that stays is `media`.
                            let name = &self.folders[kept - usize::from(kept > gone)].name;
                            let words = t!("note.removed_same", path = path, name = name).to_string();
                            // Under a Continue that waits nobody reads it.
                            if self.send_behind || self.queued == Some(Op::CommitFolders) {
                                self.unsaid.get_or_insert_with(|| words.clone());
                            }
                            self.note = Some((words, false));
                            return;
                        }
                    }
                }
                self.folders[i].check = check;
                self.folders[i].canonical = canonical;
                self.recheck_nesting();
                if self.folders[i].problem().is_some() {
                    self.warned = Some(path);
                }
            }
            Done::FoldersCommitted { committed, error } => {
                // New folders are new files to scan: the poll is brisk again.
                self.idle_polls = 0;
                let overtaken = self.overtaken(&committed);
                let stands = self.unsaid.take().or(overtaken);
                self.seed_folders(committed);
                match error {
                    Some((name, e)) => {
                        self.unsaid = stands;
                        // The server can have this one all the same, its
                        // answer lost on the way: sent again it is refused
                        // for its name, and nothing behind it goes. The
                        // server's list says, so that is asked for first.
                        self.list_unread = true;
                        self.fail(&t!("note.could_not_add", name = name), e);
                    }
                    None => {
                        // Under the busy line of what waits nobody reads it.
                        if self.queued.is_some() {
                            self.unsaid.clone_from(&stands);
                        }
                        self.note = stands.map(|words| (words, false));
                        // A folder added while these were on their way, or
                        // one about to be picked or typed now, is this
                        // screen's to send yet; and a name being typed here
                        // would take the next screen's keys.
                        let more = self.folders.iter().any(|f| !f.committed)
                            || self.editing.is_some()
                            || self.queued.as_ref().is_some_and(Op::is_of_the_folders)
                            || self.send_behind
                            || matches!(self.modal, Modal::PathEntry(_) | Modal::Browser(_));
                        if self.screen == Screen::Folders && !more {
                            self.screen = Screen::Extras;
                            // The server has had its say, which the check
                            // left to it: back here, the row's gold is enough.
                            self.warned = None;
                        }
                    }
                }
            }
            Done::AdminCreated(Ok(token)) => {
                self.public = false;
                // The question whether to go without a login is answered.
                if self.modal == Modal::SkipWarning {
                    self.modal = Modal::None;
                }
                // Creating the first user closed the open-admin window; swap
                // in a token-carrying client so the rest of the wizard (and
                // any job the worker gets from now on) stays authorized.
                match Client::new(&self.client.server()) {
                    Ok(fresh) => self.client = Arc::new(fresh.with_token(Some(token))),
                    Err(e) => return self.fail(&t!("note.keep_session"), e),
                }
                self.remember_session();
                self.note = None;
                self.screen = Screen::Done;
                self.queue(Op::LoadDone, t!("busy.fetching_qc"));
            }
            Done::AdminCreated(Err(e)) => self.fail(&t!("note.create_login_failed"), e),
            Done::ExtrasCommitted { applied, error } => {
                // An extra switched on (discovery, say) queues passes of its
                // own: the poll is brisk again.
                self.idle_polls = 0;
                for (i, on) in applied {
                    self.extras_done[i] = Some(on);
                }
                match error {
                    Some((label, e)) => {
                        let label = match label {
                            l if l == "updates" => t!("extras_label.updates").to_string(),
                            l if l == "server audio" => t!("extras_label.audio").to_string(),
                            l if l == "federation" => t!("extras_label.federation").to_string(),
                            _ => t!("extras_label.discovery").to_string(),
                        };
                        self.fail(&t!("note.extras_failed", label = label), e)
                    }
                    None => {
                        self.note = None;
                        // Not from under someone who went back meanwhile.
                        if self.screen == Screen::Extras {
                            self.screen = Screen::Login;
                        }
                    }
                }
            }
            Done::Iroh(result) => {
                match result {
                    Ok(status) => match status.qr.as_deref() {
                        Some(ticket) if status.enabled => match qr_lines(ticket) {
                            Some(lines) => {
                                self.qr = Some(lines);
                                self.qr_art = qr_art(ticket);
                                self.qr_note =
                                    t!("qc.scan_app").to_string();
                            }
                            None => {
                                self.qr_note =
                                    t!("qc.on_panel").to_string();
                            }
                        },
                        _ if !status.enabled => {
                            self.qr_note =
                                t!("qc.off_panel").to_string();
                        }
                        _ => {
                            self.qr_note =
                                t!("qc.starting").to_string();
                        }
                    },
                    Err(e) => self.fail(&t!("note.qc_state_failed"), e),
                }
                // Scan progress is wizard chrome — the standalone QR page
                // has no scan of its own to narrate.
                if !self.standalone {
                    self.queue(Op::PollProgress, "");
                }
            }
            Done::Progress(rows) => {
                self.last_poll = Instant::now();
                match &rows {
                    Ok(ProgressReport::Idle) => self.idle_polls = self.idle_polls.saturating_add(1),
                    Ok(ProgressReport::Files(rows)) if rows.is_empty() => {
                        self.idle_polls = self.idle_polls.saturating_add(1);
                    }
                    Ok(_) => self.idle_polls = 0,
                    Err(_) => {}
                }
                match rows {
                    Ok(ProgressReport::Idle) => {
                        self.scan = Some(ScanWidget {
                            step: t!("scan.complete").to_string(),
                            pct: Some(100),
                            detail: String::new(),
                        });
                    }
                    Ok(ProgressReport::Files(rows)) if rows.is_empty() => {
                        self.scan = Some(ScanWidget {
                            step: t!("scan.complete").to_string(),
                            pct: Some(100),
                            detail: String::new(),
                        });
                    }
                    Ok(ProgressReport::Enrichment { pass, attempted, total, more }) => {
                        let more = if more {
                            t!("scan.more_queued").to_string()
                        } else {
                            String::new()
                        };
                        let (pct, detail) = match total {
                            Some(total) if total > 0 => (
                                Some(((attempted * 100) / total).min(100) as u32),
                                t!(
                                    "scan.detail_of",
                                    attempted = attempted,
                                    total = total,
                                    more = more
                                )
                                .to_string(),
                            ),
                            _ => (
                                None,
                                t!("scan.detail_count", attempted = attempted, more = more)
                                    .to_string(),
                            ),
                        };
                        self.scan =
                            Some(ScanWidget { step: enrichment_name(&pass), pct, detail });
                    }
                    Ok(ProgressReport::Files(rows)) => {
                        let row = &rows[0];
                        let more =
                            if rows.len() > 1 { t!("scan.more_queued").to_string() } else { String::new() };
                        self.scan = Some(ScanWidget {
                            step: t!("scan.step_files", vpath = row.vpath).to_string(),
                            pct: row.pct,
                            detail: t!(
                                "scan.detail_tracks",
                                scanned = row.scanned,
                                more = more
                            )
                            .to_string(),
                        });
                    }
                    // Progress is garnish; a hiccup should never mark the
                    // Done screen with an error.
                    Err(_) => {}
                }
            }
        }
    }

    fn fail(&mut self, what: &str, e: ApiError) {
        self.note = Some((format!("{what}: {e}"), true));
    }

    fn remember_session(&mut self) {
        let server = self.client.server();
        // House rule (tui::remember): a config that fails to LOAD is never
        // overwritten with defaults — this run just doesn't get saved.
        match config::load() {
            Ok(mut cfg) => {
                config::touch_server(&mut cfg, &server, Some(self.username.value().to_string()));
                if let Err(e) = config::save(&cfg) {
                    self.note = Some((t!("note.settings_save_failed", err = e).to_string(), false));
                }
            }
            Err(e) => self.note = Some((t!("note.settings_not_saved", err = e).to_string(), false)),
        }
        match config::load_credentials() {
            Ok(mut creds) => {
                config::store_token(&mut creds, &server, self.client.token().map(String::from));
                if let Err(e) = config::save_credentials(&creds) {
                    self.note = Some((t!("note.session_save_failed", err = e).to_string(), false));
                }
            }
            Err(e) => self.note = Some((t!("note.session_not_saved", err = e).to_string(), false)),
        }
    }
}

// ── Pure helpers (unit-tested below) ────────────────────────────────────────

/// A vpath the server will accept: letters, digits and dashes only.
pub(crate) fn sanitize_name(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true; // no leading dash
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// A path fitted into `width` cells with its TAIL kept — `…` plus as
/// many whole graphemes from the end as fill `width − 1` cells when it
/// overflows. Returns whether it clipped, so the caller can hang the full
/// path on a tooltip. Cells, not characters: a folder named in Japanese
/// takes two a character, and counting characters ran the tail past its
/// cell, where the leaf the ellipsis exists to keep was the part cut.
pub(crate) fn ellipsize_path_start(path: &str, width: usize) -> (String, bool) {
    use unicode_segmentation::UnicodeSegmentation;
    if kit::width(path) <= width || width == 0 {
        return (path.to_string(), false);
    }
    let budget = width.saturating_sub(1);
    let (mut used, mut start) = (0, path.len());
    for (at, grapheme) in path.grapheme_indices(true).rev() {
        used += kit::grapheme_cells(grapheme);
        if used > budget {
            break;
        }
        start = at;
    }
    (format!("{}{}", g("…", "»"), &path[start..]), true)
}

/// The default name for a folder: its basename, sanitized.
pub(crate) fn derive_name(path: &str) -> String {
    let base = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("");
    let clean = sanitize_name(base);
    if clean.is_empty() { "folder".to_string() } else { clean }
}

/// Re-derive every non-user-named folder's name for the current shape of the
/// list: one folder is simply `media`; several get basename-derived names,
/// deduplicated with numeric suffixes. Names the user typed are never
/// touched (they only join dedup as taken). The libraries `on_server`, each
/// (name, path), are taken names too, in the list or not, and a folder
/// beside them is not the only one: the server refuses a name twice.
pub(crate) fn sync_names(folders: &mut [Folder], on_server: &[(String, String)]) {
    let single = folders.len() == 1 && on_server.is_empty();
    let mut taken: Vec<String> = folders
        .iter()
        .filter(|f| f.named_by_user || f.committed)
        .map(|f| f.name.clone())
        .chain(on_server.iter().map(|(name, _)| name.clone()))
        .collect();
    for folder in folders.iter_mut() {
        if folder.named_by_user || folder.committed {
            continue;
        }
        let base = if single { SINGLE_NAME.to_string() } else { derive_name(&folder.path) };
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) {
            name = format!("{base}-{n}");
            n += 1;
        }
        taken.push(name.clone());
        folder.name = name;
    }
}

/// Join a listing's server-native path with a child entry. The separator is
/// whichever family the path already uses — the server may be Windows.
pub(crate) fn join_server_path(path: &str, child: &str) -> String {
    let sep = if path.contains('\\') { '\\' } else { '/' };
    if path.ends_with(sep) {
        format!("{path}{child}")
    } else {
        format!("{path}{sep}{child}")
    }
}

/// The parent of a server-native path, or None at a root.
pub(crate) fn parent_server_path(path: &str) -> Option<String> {
    let sep = if path.contains('\\') { '\\' } else { '/' };
    let trimmed = path.trim_end_matches(sep);
    let cut = trimmed.rfind(sep)?;
    let parent = &trimmed[..cut];
    if parent.is_empty() {
        // "/music" → "/" ; "C:" has no parent worth visiting.
        if sep == '/' { Some("/".to_string()) } else { None }
    } else {
        Some(parent.to_string())
    }
}

/// Split the type-a-path draft into (dir-part to list, partial segment).
/// The dir-part keeps its trailing separator; an empty or separator-less
/// draft completes against the server user's home ("~", which the admin
/// file-explorer resolves).
/// The wizard user's home directory — the meaning of a typed `~`.
/// (Completion is LOCAL: the wizard is a same-machine first-run tool,
/// and its primary affordance — the native picker — already speaks the
/// local filesystem. The server validates every folder at commit.)
pub(crate) fn local_home() -> Option<String> {
    std::env::var("HOME")
        .ok()
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var("USERPROFILE").ok().filter(|h| !h.is_empty()))
}

/// A typed path, tidied the way the wizard's path modal tidies its own —
/// shared with the GUI's torrent picker, so the two roads agree. A leading
/// `~` becomes the local home the moment it is typed (a bare `~` gains its
/// separator, so the listing lands INSIDE the home instead of its parent);
/// doubled separators collapse — typing `/` right after a completion that
/// already ended with one is natural (a leading pair survives for UNC
/// paths). The cursor keeps its distance from the end. `None` when the
/// text was already tidy.
pub(crate) fn tidy_path_input(input: &Input) -> Option<Input> {
    let raw = input.value();
    let mut text = raw.to_string();
    if (raw == "~" || raw.starts_with("~/") || raw.starts_with("~\\"))
        && let Some(home) = local_home()
    {
        let home = home.trim_end_matches(['/', '\\']).to_string();
        let replacement = if raw == "~" {
            let sep = if home.contains('\\') { '\\' } else { '/' };
            format!("{home}{sep}")
        } else {
            home
        };
        text = raw.replacen('~', &replacement, 1);
    }
    let mut cleaned = String::with_capacity(text.len());
    let mut prev_sep = false;
    for (i, ch) in text.chars().enumerate() {
        let is_sep = ch == '/' || ch == '\\';
        if is_sep && prev_sep && i != 1 {
            continue;
        }
        prev_sep = is_sep;
        cleaned.push(ch);
    }
    if cleaned == raw {
        return None;
    }
    let from_end = raw.chars().count().saturating_sub(input.cursor());
    let cursor = cleaned.chars().count().saturating_sub(from_end);
    Some(Input::new(cleaned).with_cursor(cursor))
}

/// List a LOCAL directory's subdirectories (symlinks resolved), sorted
/// case-insensitively — run on the worker: a dead network mount can
/// hang `read_dir`, and the UI never blocks.
fn local_list(dir: &str) -> Result<crate::api::types::DirListing, String> {
    use crate::api::types::{DirEntry, DirListing};
    if dir.is_empty() {
        return Err("nothing to list".to_string());
    }
    let entries = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let mut names: Vec<String> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let kind = entry.file_type().ok()?;
            let is_dir =
                kind.is_dir() || (kind.is_symlink() && std::fs::metadata(entry.path()).ok()?.is_dir());
            is_dir.then(|| entry.file_name().to_string_lossy().into_owned())
        })
        .collect();
    names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    let trimmed = dir.trim_end_matches(['/', '\\']);
    let path =
        if trimmed.is_empty() || trimmed.ends_with(':') { dir.to_string() } else { trimmed.to_string() };
    Ok(DirListing {
        path,
        directories: names.into_iter().map(|name| DirEntry { name }).collect(),
        files: Vec::new(),
    })
}

pub(crate) fn split_input(text: &str) -> (String, String) {
    let cut = text.rfind(['/', '\\']);
    match cut {
        Some(i) => (text[..=i].to_string(), text[i + 1..].to_string()),
        None => ("~".to_string(), text.to_string()),
    }
}

/// Case-folded prefix test (mac and Windows server filesystems are
/// case-insensitive; on Linux this is merely forgiving).
pub(crate) fn starts_with_fold(name: &str, prefix: &str) -> bool {
    let mut name_chars = name.chars();
    prefix.chars().all(|p| {
        name_chars
            .next()
            .is_some_and(|n| n.to_lowercase().eq(p.to_lowercase()))
    })
}

/// The longest common prefix of the suggestions, case-insensitively, in the
/// first entry's own casing. Borrowed names or owned ones alike.
pub(crate) fn common_prefix<S: AsRef<str>>(items: &[S]) -> String {
    let Some(first) = items.first().map(AsRef::as_ref) else { return String::new() };
    let mut len = first.chars().count();
    for item in &items[1..] {
        let matched = first
            .chars()
            .zip(item.as_ref().chars())
            .take_while(|(a, b)| a.to_lowercase().eq(b.to_lowercase()))
            .count();
        len = len.min(matched);
    }
    first.chars().take(len).collect()
}

/// The pairing ticket as a real picture — black modules on their own white
/// quiet zone, PNG-encoded so [`tui::graphics`] can draw it through
/// whatever pixel protocol the terminal answered. Rendered generously
/// (8 px a module) so the protocol only ever scales it down.
// pub(crate): the GUI's pairing modal draws the same ticket the wizard
// does, through the same two paths.
pub(crate) fn qr_art(data: &str) -> Option<crate::tui::art::Art> {
    const SCALE: u32 = 8;
    const QUIET: u32 = 4; // modules of quiet zone each side, per the QR spec
    let code = qrcode::QrCode::new(data.as_bytes()).ok()?;
    let modules = code.width() as u32;
    let side = (modules + QUIET * 2) * SCALE;
    let mut img = image::GrayImage::from_pixel(side, side, image::Luma([255u8]));
    for (i, color) in code.to_colors().iter().enumerate() {
        if *color == qrcode::Color::Dark {
            let mx = (i as u32 % modules + QUIET) * SCALE;
            let my = (i as u32 / modules + QUIET) * SCALE;
            for dy in 0..SCALE {
                for dx in 0..SCALE {
                    img.put_pixel(mx + dx, my + dy, image::Luma([0u8]));
                }
            }
        }
    }
    let mut png = Vec::new();
    image::DynamicImage::ImageLuma8(img)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    // Hard-edged: a renderer that scales it itself keeps the modules square.
    crate::tui::art::decode(&png).map(crate::tui::art::Art::into_crisp)
}

/// The pairing ticket as unicode half-blocks, light-on-dark so it scans off
/// a dark terminal. No rendered quiet zone: an inverted code's quiet zone
/// must be DARK, and the page already surrounds the block with empty dark
/// cells wider than the spec's four modules — rendering it again only cost
/// four rows and columns this render can't spare.
pub(crate) fn qr_lines(data: &str) -> Option<Vec<String>> {
    use qrcode::render::unicode::Dense1x2;
    let code = qrcode::QrCode::new(data.as_bytes()).ok()?;
    let rendered = code
        .render::<Dense1x2>()
        .dark_color(Dense1x2::Light)
        .light_color(Dense1x2::Dark)
        .quiet_zone(false)
        .build();
    Some(rendered.lines().map(str::to_string).collect())
}

/// Hand a URL to the OS's opener, detached. `MSTREAM_NO_OPEN` is the test
/// seam — harnesses assert the note instead of popping browsers. Returns
/// whether an opener was actually launched; headless callers put the URL
/// itself in the note so it can be copied over SSH.
fn open_url(url: &str) -> bool {
    if std::env::var("MSTREAM_NO_OPEN").is_ok_and(|v| !v.is_empty() && v != "0") {
        return false;
    }
    #[cfg(target_os = "macos")]
    let launched = std::process::Command::new("open").arg(url).spawn().is_ok();
    // Explorer, not `cmd /c start`: cmd.exe reads `&` and `%VAR%` in the
    // URL as its own syntax. With the default error mode: the wizard's
    // window host quiets its own crash dialogs, and Explorer is not ours.
    #[cfg(target_os = "windows")]
    let launched = {
        let mut command = std::process::Command::new("explorer.exe");
        command.arg(url);
        crate::gpu_pick::default_error_mode(&mut command, 0);
        command.spawn().is_ok()
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let launched = std::process::Command::new("xdg-open").arg(url).spawn().is_ok();
    launched
}

// ── Entry ────────────────────────────────────────────────────────────────────

pub fn run(args: SetupArgs) -> i32 {
    let server = match crate::api::server_url::normalize(&args.server) {
        Ok(server) => server,
        Err(e) => {
            eprintln!("mstream-player: {e}");
            return 1;
        }
    };
    let client = match Client::new(&server) {
        // Deliberately tokenless: the wizard is ONE-TIME onboarding. A
        // server whose admin account exists answers the boot ping with 401,
        // and that 401 IS the gate — the wizard parks on an "already set
        // up" screen pointing at the admin panel (operator decision,
        // mStream#915: post-setup management belongs to the admin surfaces,
        // not a reopened wizard). The hidden --token seam stays for the
        // harness legs that drive the wizard against configured servers.
        Ok(client) => client.with_token(args.token),
        Err(e) => {
            eprintln!("mstream-player: {e}");
            return 1;
        }
    };

    let mut wizard = Wizard::new(client);
    wizard.lang = boot_language();
    wizard.queue(Op::Ping, t!("busy.reaching"));
    // The window forks here, with the first op queued for the face to send
    // while the window is built, and the language set, which the window
    // reads once as it starts to load faces for it.
    #[cfg(feature = "window")]
    if args.window {
        return run_window(wizard);
    }
    run_tui(wizard)
}

#[derive(Args)]
pub struct QrArgs {
    /// The server to ask — defaults to the saved session's server
    #[arg(long)]
    server: Option<String>,

    /// Auth token override (default: the saved session's token)
    #[arg(long, hide = true)]
    token: Option<String>,

    /// The page in the player's own window, as `setup --window` is the
    /// wizard's. Only in a build with the `window` feature.
    #[cfg(feature = "window")]
    #[arg(long, hide = true)]
    pub(crate) window: bool,
}

/// The Done screen alone, as its own command: the Quick Connect QR for
/// whenever someone wants to point a phone at it again.
pub fn run_qr(args: QrArgs) -> i32 {
    let client = match Client::resolve(args.server.as_deref(), args.token.as_deref()) {
        Ok(client) => client,
        Err(e) => {
            eprintln!("mstream-player: {e}");
            return 1;
        }
    };
    let mut wizard = Wizard::new(client);
    wizard.lang = boot_language();
    wizard.standalone = true;
    wizard.screen = Screen::Done;
    wizard.queue(Op::LoadDone, t!("busy.fetching_qc"));
    // The window forks where the wizard's does, for the same reasons.
    #[cfg(feature = "window")]
    if args.window {
        return run_window(wizard);
    }
    run_tui(wizard)
}

/// The window title for each wizard-family surface. English on purpose —
/// window chrome, not wizard copy, and stable for anyone scripting against
/// window titles.
pub(crate) fn session_title(standalone: bool) -> &'static str {
    if standalone { "mStream Quick Connect" } else { "mStream Setup" }
}

/// Both entries in the player's own window (`setup --window`, `qr
/// --window`): `gui::run`'s window arm with the wizard as the face. The
/// terminal is never touched on the way: the title stack, the ground lease,
/// the pixel probe, the frames and the mouse capture are [`run_tui`]'s, and
/// the window has its own of each. No instance lock is taken, so a page
/// opens beside an open player as the terminal's `qr` always has, and the
/// exit code is the window's: 0 every way out of the wizard and for the
/// close button, [`NO_WINDOW`](crate::gui::window::NO_WINDOW) when no
/// window opens, 1 when a frame fails.
#[cfg(feature = "window")]
fn run_window(wizard: Wizard) -> i32 {
    // A window that cannot open on this desktop says so and leaves, with
    // the no-window code a launcher falls back on (window/mod.rs has the
    // one case).
    #[cfg(target_os = "linux")]
    if let Some(line) = crate::gui::window::x11_keyboard_missing() {
        eprintln!("{line}");
        return crate::gui::window::NO_WINDOW;
    }
    // The window is not the terminal that launched it, so the palette and
    // the glyphs are pinned to the window's before anything draws; nothing
    // above asked for either (`Wizard::new` reads no colour), so the pins
    // land.
    theme::pin_truecolor();
    theme::pin_modern_glyphs();
    let (to_worker, from_worker) = spawn_worker();
    crate::gui::window::run(Box::new(face::WizardFace::new(wizard, to_worker, from_worker)), None)
}

/// The shared terminal session around both entries: ground lease, pixel
/// probe, mouse capture, pointer contract, event loop, teardown.
fn run_tui(mut wizard: Wizard) -> i32 {
    let (to_worker, from_worker) = spawn_worker();

    // Name the window for the session; the drop restores whatever title the
    // terminal had (XTWINOPS title stack — terminals without one ignore the
    // push/pop and just keep the set title, which a closing window discards
    // anyway). Every popped-up wizard window is NAMED ours even where its
    // icon can't be.
    let _title = crate::tui::WindowTitle::claim(session_title(wizard.standalone));

    // Claim the window background BEFORE ratatui takes the terminal — the
    // OSC 11 query runs its own raw-mode transaction on the tty. Owning
    // the default background is what colors the margin pixels the terminal
    // reserves around the cell grid; cell fills alone would leave the
    // fixed ground inside a border of the user's own background.
    let claim = theme::acquire_ground();
    let ground_guard = GroundGuard;

    // Ask about pixels while nothing else is talking on stdio — the probe
    // runs its own bounded raw-mode transaction, and ratatui::init below
    // re-asserts terminal state behind it (the player's own ordering).
    wizard.adopt_graphics(crate::tui::graphics::Graphics::probe());

    // The wizard's palette is its interface: not subject to NO_COLOR.
    crate::console::keep_colors();
    // Frames written whole, like the player's (`kit::frames`).
    let mut terminal = crate::kit::frames::init();
    // A wizard whose buttons cannot be clicked is half a wizard; like the
    // player, a terminal that refuses mouse reports still works by keys.
    let mouse_on = execute!(std::io::stdout(), EnableMouseCapture).is_ok();
    if let Some(seq) = claim {
        let _ = execute!(std::io::stdout(), ratatui::crossterm::style::Print(seq));
    }
    // Announce the arrow base — without this, terminals keep their text
    // beam until the pointer first crosses a clickable.
    set_pointer_shape(false, mouse_on);
    // The terminal's mouse dialect: Apple Terminal's release echo is the
    // wizard's surface's to swallow ([`input`]); the window never sets it.
    wizard.ui.set_echo_dialect(crate::kit::apple_dialect());
    let outcome = event_loop(&mut terminal, &mut wizard, mouse_on, &to_worker, &from_worker);
    // Still on the alternate screen, where kitty keeps the pictures.
    crate::tui::graphics::release_all();
    if mouse_on {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        let _ = execute!(std::io::stdout(), ratatui::crossterm::style::Print(POINTER_RESET));
    }
    ratatui::restore();
    // Hand the background back before anything adaptive (the player, the
    // shell) takes the screen.
    drop(ground_guard);

    match outcome {
        Ok(Outcome::Quit) => 0,
        Err(e) => {
            eprintln!("mstream-player: {e}");
            1
        }
    }
}

/// The terminal's loop: a frame, then the first input to arrive within the
/// frame's wait, with everything queued behind it drained before the next
/// draw. A zero wait is a progress poll that is due: the loop redraws at
/// once and reads no input first, as it always did, so the poll's op is
/// dispatched before any pending key can queue one of its own.
fn event_loop(
    terminal: &mut crate::kit::frames::PageTerminal,
    wizard: &mut Wizard,
    mouse_on: bool,
    to_worker: &Sender<(Arc<Client>, Job)>,
    from_worker: &Receiver<Done>,
) -> std::io::Result<Outcome> {
    wizard.gate = true;
    loop {
        let wait = frame(
            terminal,
            wizard,
            &mut |hand| set_pointer_shape(hand, mouse_on),
            to_worker,
            from_worker,
        )?;
        if wait.is_zero() || !event::poll(wait)? {
            continue;
        }
        wizard.dirty = true;
        // Drain everything queued before the next draw: mouse capture arms
        // any-motion tracking, so a sweep of the pointer is one event per
        // cell crossed — pointer updates are cheap, but each must not cost
        // a frame (the player's collapse-moves lesson).
        let mut inputs = vec![event::read()?];
        while event::poll(Duration::ZERO)? {
            inputs.push(event::read()?);
        }
        for one in inputs {
            if let Some(outcome) = input(wizard, one) {
                return Ok(outcome);
            }
        }
    }
}

/// The loop's frame half: one frame drawn, the worker's answers folded
/// in and the next op handed to it, the per-frame pumps run, and the wait
/// until the next frame is wanted, which the caller sleeps on while it
/// listens for input. Generic over the backend, as the GUI's frame half
/// is, so a window's terminal draws the wizard as the terminal's does;
/// `pointer` is told each time the hand should show or stop showing,
/// which a terminal writes as OSC 22 and a window sets as its cursor.
pub(crate) fn frame<B>(
    terminal: &mut ratatui::Terminal<B>,
    wizard: &mut Wizard,
    pointer: &mut dyn FnMut(bool),
    to_worker: &Sender<(Arc<Client>, Job)>,
    from_worker: &Receiver<Done>,
) -> std::io::Result<Duration>
where
    B: ratatui::backend::Backend<Error = std::io::Error>,
{
    frame_drawn(terminal, wizard, pointer, to_worker, from_worker, &mut |frame, wizard| {
        cells::render(frame, wizard);
        None
    })
}

/// [`frame`] with its draw handed in: `draw` draws the one frame and says
/// whether the pointer is over something clickable in what it drew, or
/// None for the cells' surface to say, as it says for every frame drawn in
/// cells. The window's face draws the wizard with egui through it
/// (face.rs); the worker's answers, the dispatch, the checks, the poll, the
/// held arrow and the tooltip's dwell are this one frame half's either way.
pub(crate) fn frame_drawn<B>(
    terminal: &mut ratatui::Terminal<B>,
    wizard: &mut Wizard,
    pointer: &mut dyn FnMut(bool),
    to_worker: &Sender<(Arc<Client>, Job)>,
    from_worker: &Receiver<Done>,
    draw: &mut dyn FnMut(&mut ratatui::Frame, &mut Wizard) -> Option<bool>,
) -> std::io::Result<Duration>
where
    B: ratatui::backend::Backend<Error = std::io::Error>,
{
    // Fold in whatever the worker finished before the frame is drawn:
    // folded in after, an answer missed the frame it could have been on and
    // waited out a whole poll for the next (performance audit #82).
    loop {
        match from_worker.try_recv() {
            Ok(done) => wizard.apply(done),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                wizard.note =
                    Some((t!("note.worker_gone").to_string(), true));
                wizard.dirty = true;
                break;
            }
        }
        wizard.dirty = true;
    }
    wizard.flight.track(wizard.sent.is_some());
    wizard.open_browser();

    let mut hand = None;
    if !wizard.gate || wizard.dirty || wizard.ui.stale() || wizard.drawn.elapsed() >= REDRAW_ANYWAY {
        terminal.draw(|frame| hand = draw(frame, wizard))?;
        crate::tui::graphics::release_dropped();
        wizard.drawn = Instant::now();
        wizard.dirty = false;
    }

    // Then hand it the next op.
    if !wizard.pending_validate.is_empty() {
        wizard.checks.arm();
    }
    wizard.dispatch_queued(to_worker);
    wizard.flight.track(wizard.sent.is_some());

    // The hand cursor follows whether the pointer is over anything
    // clickable in the frame just drawn: what the draw said, or the cells'.
    let over = hand.unwrap_or_else(|| wizard.ui.hovering_clickable());
    if over != wizard.hand {
        wizard.hand = over;
        pointer(over);
    }

    // A held scrollbar arrow keeps stepping until the button lifts.
    if let Some(act) = wizard.ui.hold_action() {
        wizard.act(act);
        wizard.dirty = true;
    }

    // Tooltip dwell. Tips can't leak through modals — render drops
    // the base registries while one is up, so whatever is registered
    // belongs to the layer on top.
    wizard.ui.dwell_tick();

    // The scan's progress is due (backing off once the scan reports Idle,
    // performance audit #116): the poll is queued, and the frame that
    // sends it is wanted now, not after a wait for input.
    if wizard.poll_due() {
        wizard.queued = Some(Op::PollProgress);
        wizard.dirty = true;
        return Ok(Duration::ZERO);
    }

    // A modal opened, closed or moved in a window: this frame drew the
    // wordmark by last frame's footprints, so it is bare under a modal
    // that just opened and still the figlet where one just closed. The
    // frame that draws it by these comes now rather than a poll later, as
    // the GUI's hot frame does. A terminal draws no differently by them.
    if wizard.graphics.is_hosted() && wizard.ui.overlays_moved() {
        return Ok(Duration::ZERO);
    }
    // Brisk only where a pass that finds nothing skips its draw (the
    // terminal): the wizard's window draws every pass.
    if !wizard.gate {
        return Ok(POLL);
    }
    Ok(wizard.checks.wait(wizard.flight.wait(POLL)))
}

/// The loop's input half, for one event: a key, a press, the pointer's
/// motion, the wheel. `Some` when the event ended the wizard. A resize
/// asks nothing of it (render reads the frame's area on every draw), and
/// neither does a paste: the terminal's bracketed paste is never turned
/// on, and a window types its pastes as keys.
pub(crate) fn input(wizard: &mut Wizard, event: TermEvent) -> Option<Outcome> {
    match event {
        TermEvent::Key(key) if key.kind == KeyEventKind::Press => {
            // Typing dismisses a tooltip (the dwell re-arms if the
            // pointer just sits there, like native tooltips).
            wizard.ui.dismiss_tooltip();
            if key.modifiers.contains(KeyModifiers::CONTROL)
                && key.code == KeyCode::Char('c')
            {
                return Some(Outcome::Quit);
            }
            handle_key(wizard, key)
        }
        TermEvent::Mouse(mouse) => {
            let at = Position { x: mouse.column, y: mouse.row };
            // Apple Terminal's release echo, dropped whole before the
            // press or the release reads it (the kit's `EchoFilter`).
            if wizard.ui.swallow_echo(mouse.kind, at) {
                return None;
            }
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    return press(wizard, at);
                }
                // A scrollbar interaction CAPTURES the mouse:
                // while an arrow is held or the thumb dragged,
                // sub-cell hand tremor must not retarget hover
                // onto whatever sits beside the 1-cell bar —
                // and terminals differ on whether mid-press
                // motion arrives as Drag or plain Moved, so
                // BOTH honor the capture.
                MouseEventKind::Moved => {
                    wizard.ui.motion(at);
                }
                MouseEventKind::Drag(_) => {
                    wizard.ui.motion(at);
                    if let Some(act) = wizard.ui.drag_action(at) {
                        wizard.act(act);
                    }
                }
                MouseEventKind::Up(_) => {
                    wizard.ui.release();
                }
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                    wizard.ui.pointer = Some(at);
                    let up = mouse.kind == MouseEventKind::ScrollUp;
                    if let Modal::PathEntry(draft) = &mut wizard.modal {
                        draft.scroll = if up {
                            draft.scroll.saturating_sub(1)
                        } else {
                            draft.scroll.saturating_add(1)
                        };
                    } else if wizard.screen == Screen::Folders
                        && matches!(wizard.modal, Modal::None)
                    {
                        wizard.tscroll = if up {
                            wizard.tscroll.saturating_sub(1)
                        } else {
                            wizard.tscroll.saturating_add(1)
                        };
                    }
                }
                _ => {}
            }
            None
        }
        _ => None,
    }
}

/// A left press, the way the wizard's loop takes it. Apple Terminal's
/// phantom re-click is swallowed whole; a press outside the chip being
/// renamed commits the rename first (blur is Enter's semantics), then the
/// press goes on as normal: what it hit is dispatched, and a scrollbar
/// under it arms its interaction (endcaps hold-repeat, the track a thumb
/// drag) unless a click drawn over the bar took the press (the kit's
/// rule). `Some` when an action ended the wizard.
fn press(wizard: &mut Wizard, at: Position) -> Option<Outcome> {
    if !wizard.ui.begin_press(at) {
        return None;
    }
    if let Some((row, _)) = &wizard.editing {
        let row = *row;
        let on_chip =
            wizard.ui.clicks.iter().any(|(rect, act)| *act == Act::RenameFolder(row) && rect.contains(at));
        if !on_chip {
            wizard.finish_rename();
        }
    }
    if let Some(act) = wizard.ui.hit(at)
        && let Some(outcome) = wizard.act(act)
    {
        return Some(outcome);
    }
    wizard.ui.arm_bars(at);
    None
}

/// Tab (or Right from the end of the line): accept the picked suggestion,
/// the single match, or extend to the longest common prefix — and when
/// that gains nothing, start cycling.
fn complete_path(wizard: &mut Wizard) {
    let Modal::PathEntry(draft) = &mut wizard.modal else { return };
    let suggestions: Vec<&str> = draft.suggestions().collect();
    if let Some(i) = draft.sel {
        wizard.accept_suggestion(i);
    } else if suggestions.len() == 1 {
        wizard.accept_suggestion(0);
    } else if !suggestions.is_empty() {
        let (_, partial) = split_input(draft.text.value());
        let lcp = common_prefix(&suggestions);
        if lcp.chars().count() > partial.chars().count() {
            let keep = draft.text.value().chars().count() - partial.chars().count();
            let extended =
                draft.text.value().chars().take(keep).collect::<String>() + &lcp;
            draft.text = Input::new(extended);
            // Same dir-part, narrower partial — no re-list.
            draft.sel = None;
        } else {
            draft.sel = Some(0);
        }
    }
}

fn handle_key(wizard: &mut Wizard, key: KeyEvent) -> Option<Outcome> {
    let code = key.code;
    // Text entry captures everything printable first.
    match &mut wizard.modal {
        Modal::PathEntry(draft) => {
            let at_end = draft.text.cursor() == draft.text.value().chars().count();
            match code {
                KeyCode::Esc => wizard.modal = Modal::None,
                KeyCode::Enter => {
                    let path = draft.text.value().trim().to_string();
                    wizard.modal = Modal::None;
                    if !path.is_empty() {
                        wizard.add_folder(path);
                    }
                }
                KeyCode::Down => {
                    let n = draft.suggestion_count();
                    if n > 0 {
                        draft.sel = Some(draft.sel.map_or(0, |i| (i + 1) % n));
                    }
                }
                KeyCode::Up | KeyCode::BackTab => {
                    let n = draft.suggestion_count();
                    if n > 0 {
                        draft.sel = Some(draft.sel.map_or(n - 1, |i| (i + n - 1) % n));
                    }
                }
                KeyCode::Tab => complete_path(wizard),
                // Right completes only from the END of the line (fish
                // behavior) — anywhere else it is the editor's cursor key.
                KeyCode::Right if at_end => complete_path(wizard),
                _ => {
                    // The line editor owns the rest: chars, Backspace,
                    // Delete, ←/→, Home/End, the ctrl word ops.
                    if draft
                        .text
                        .handle_event(&TermEvent::Key(key))
                        .is_some_and(|change| change.value)
                    {
                        wizard.refresh_completion();
                    }
                }
            }
            return None;
        }
        Modal::SkipWarning => {
            return match code {
                KeyCode::Esc | KeyCode::Char('b') => wizard.act(Act::SkipCancel),
                KeyCode::Enter => wizard.act(Act::SkipConfirm),
                _ => None,
            };
        }
        Modal::Language(sel) => {
            return match code {
                KeyCode::Esc => {
                    wizard.modal = Modal::None;
                    None
                }
                KeyCode::Up => {
                    *sel = sel.saturating_sub(1);
                    None
                }
                KeyCode::Down => {
                    *sel = (*sel + 1).min(LANGS.len() - 1);
                    None
                }
                KeyCode::Enter => {
                    let choice = *sel;
                    wizard.act(Act::SetLanguage(choice))
                }
                _ => None,
            };
        }
        Modal::Browser(b) => {
            return match code {
                KeyCode::Esc => wizard.act(Act::BrowseCancel),
                KeyCode::Up => {
                    b.sel = b.sel.saturating_sub(1);
                    None
                }
                KeyCode::Down => {
                    b.sel = (b.sel + 1).min(b.dirs.len().saturating_sub(1));
                    None
                }
                KeyCode::Enter | KeyCode::Right => wizard.act(Act::BrowseEnter),
                KeyCode::Left | KeyCode::Backspace => wizard.act(Act::BrowseUp),
                KeyCode::Char('a') => wizard.act(Act::BrowseAdd),
                _ => None,
            };
        }
        Modal::None => {}
    }

    if let Some((_, draft)) = &mut wizard.editing {
        match code {
            KeyCode::Esc => {
                wizard.editing = None;
            }
            KeyCode::Enter => wizard.finish_rename(),
            // The vpath charset (a-z 0-9 dash) is enforced at the gate:
            // legal characters fold to lowercase and reach the editor,
            // everything else typed is dropped. Non-character keys —
            // ←/→, Home/End, Backspace, Delete, the ctrl word ops —
            // pass straight through.
            KeyCode::Char(c) if !c.is_ascii_alphanumeric() && c != '-' => {}
            _ => {
                let key = match code {
                    KeyCode::Char(c) => {
                        KeyEvent::new(KeyCode::Char(c.to_ascii_lowercase()), key.modifiers)
                    }
                    _ => key,
                };
                draft.handle_event(&TermEvent::Key(key));
            }
        }
        return None;
    }

    match wizard.screen {
        Screen::Folders => match code {
            // ↑/↓ are the ONLY way a row gets highlighted: the first
            // press picks up the cursor (↓ from the top, ↑ from the
            // bottom), Esc puts it away again, and with it a folder dialog
            // or a browser that is still to come.
            KeyCode::Up => {
                let n = wizard.folders.len();
                if n > 0 {
                    wizard.sel = Some(wizard.sel.map_or(n - 1, |s| s.saturating_sub(1)));
                }
                None
            }
            KeyCode::Down => {
                let n = wizard.folders.len();
                if n > 0 {
                    wizard.sel = Some(wizard.sel.map_or(0, |s| (s + 1).min(n - 1)));
                }
                None
            }
            KeyCode::Esc => {
                wizard.sel = None;
                wizard.stop_browsing();
                None
            }
            KeyCode::Enter => match wizard.sel {
                Some(s) => wizard.act(Act::RenameFolder(s)),
                None => None,
            },
            KeyCode::Char('b') => wizard.act(Act::BrowseNative),
            KeyCode::Char('t') => wizard.act(Act::TypePath),
            KeyCode::Char('l') => wizard.act(Act::OpenLanguage),
            KeyCode::Char('r') | KeyCode::Delete => wizard.act(Act::RemoveFolder),
            KeyCode::Char('c') => wizard.act(Act::ContinueFolders),
            KeyCode::Char('q') => Some(Outcome::Quit),
            _ => None,
        },
        Screen::Login => match code {
            KeyCode::Tab | KeyCode::Down => {
                wizard.field = match wizard.field {
                    LoginField::Username => LoginField::Password,
                    LoginField::Password => LoginField::Confirm,
                    LoginField::Confirm => LoginField::Username,
                };
                None
            }
            KeyCode::BackTab | KeyCode::Up => {
                wizard.field = match wizard.field {
                    LoginField::Username => LoginField::Confirm,
                    LoginField::Password => LoginField::Username,
                    LoginField::Confirm => LoginField::Password,
                };
                None
            }
            KeyCode::Enter => wizard.act(Act::CreateAdmin),
            KeyCode::Esc => wizard.act(Act::BackToExtras),
            KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                wizard.act(Act::SkipLogin)
            }
            // The focused field's line editor takes everything else —
            // chars, Backspace, Delete, ←/→, Home/End, the ctrl ops.
            _ => {
                let field = match wizard.field {
                    LoginField::Username => &mut wizard.username,
                    LoginField::Password => &mut wizard.password,
                    LoginField::Confirm => &mut wizard.confirm,
                };
                field.handle_event(&TermEvent::Key(key));
                None
            }
        },
        Screen::Extras => match code {
            KeyCode::Up => {
                let n = wizard.extras.len();
                wizard.extras_sel =
                    Some(wizard.extras_sel.map_or(n - 1, |s| s.saturating_sub(1)));
                None
            }
            KeyCode::Down => {
                let n = wizard.extras.len();
                wizard.extras_sel = Some(wizard.extras_sel.map_or(0, |s| (s + 1).min(n - 1)));
                None
            }
            KeyCode::Char(' ') | KeyCode::Enter => match wizard.extras_sel {
                Some(i) => wizard.act(Act::Toggle(i)),
                None => None,
            },
            KeyCode::Esc => wizard.act(Act::BackToFolders),
            KeyCode::Char('c') => wizard.act(Act::ContinueExtras),
            KeyCode::Char('q') => Some(Outcome::Quit),
            _ => None,
        },
        Screen::Done => match code {
            KeyCode::Down => {
                wizard.done_sel =
                    Some(wizard.done_sel.map_or(0, |i| (i + 1).min(DONE_ACTIONS - 1)));
                None
            }
            KeyCode::Up => {
                wizard.done_sel =
                    Some(wizard.done_sel.map_or(DONE_ACTIONS - 1, |i| i.saturating_sub(1)));
                None
            }
            KeyCode::Enter => match wizard.done_sel {
                Some(i) => wizard.act(done_action(i)),
                None => None,
            },
            KeyCode::Char('f') | KeyCode::Char('q') | KeyCode::Esc => wizard.act(Act::Finish),
            _ => None,
        },
    }
}

// ── Shared with the drawing ──────────────────────────────────────────────────
//
// Kept here rather than in cells.rs, because the model or the crate reaches
// them too: the pass names `apply` words the scan widget with, the glyph
// fallback every cells view calls (`crate::setup::g`), and the wordmark
// `adopt_graphics` builds. The window's egui view (egui_view.rs) draws the
// same wordmark and the same remove tip.

/// An enrichment pass's display name, in the current language. Unknown
/// kinds (a future server) show their wire name rather than nothing.
fn enrichment_name(pass: &str) -> String {
    match pass {
        "waveform" => t!("scan.pass_waveform").to_string(),
        "albumart" => t!("scan.pass_albumart").to_string(),
        "lyrics" => t!("scan.pass_lyrics").to_string(),
        "discovery" => t!("scan.pass_discovery").to_string(),
        "audioanalysis" => t!("scan.pass_audioanalysis").to_string(),
        "acoustid" => t!("scan.pass_acoustid").to_string(),
        other => other.to_string(),
    }
}

/// A fancy glyph, or its CP437-safe stand-in on bare conhost - whose
/// raster/legacy fonts draw the fancy set as '?' (found live: the row
/// selector rendered as a question mark; mStream#908 smoke follow-up).
/// The stand-ins keep the shape language: CP437 has its own triangles,
/// squares, and dots. Every self-identifying terminal keeps the originals.
pub(crate) fn g(fancy: &'static str, plain: &'static str) -> &'static str {
    if crate::kit::theme::legacy_conhost() { plain } else { fancy }
}

/// The tooltip on a folder row's remove, in both drawing halves. English
/// and untranslated, as it has always been: the owner rules on it apart.
const REMOVE_TIP: &str = "Remove this folder";

/// The wordmark's picture, with its alpha: [`logo_art`] flattens it for a
/// terminal's protocols, and the window's egui view lays it over its ground
/// as it is (egui_view.rs).
const LOGO_PNG: &[u8] = include_bytes!("mstream-logo-dark.png");

/// The real wordmark, for terminals that draw pixels: the webapp's vector
/// logo recolored to this kit's palette (no official dark variant exists —
/// the webapp's and the mobile app's marks are both navy, drawn for light
/// grounds) and rasterized with alpha at build time. Flattened here onto
/// the theme ground: the picture only ever draws on an OWNED ground, so
/// the flatten color is exactly what sits behind it — and sixel, which
/// has no alpha, gets correct pixels for free.
fn logo_art(ground: (u8, u8, u8)) -> Option<crate::tui::art::Art> {
    let img = image::load_from_memory(LOGO_PNG).ok()?.to_rgba8();
    let (gr, gg, gb) = ground;
    let mut flat = image::RgbImage::new(img.width(), img.height());
    for (x, y, px) in img.enumerate_pixels() {
        let [r, g, b, a] = px.0;
        let a = a as u32;
        let blend = |c: u8, g: u8| ((c as u32 * a + g as u32 * (255 - a)) / 255) as u8;
        flat.put_pixel(x, y, image::Rgb([blend(r, gr), blend(g, gg), blend(b, gb)]));
    }
    let mut png_out = Vec::new();
    image::DynamicImage::ImageRgb8(flat)
        .write_to(&mut std::io::Cursor::new(&mut png_out), image::ImageFormat::Png)
        .ok()?;
    crate::tui::art::decode(&png_out)
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use ratatui::layout::Rect;

    use super::cells::{footer_hint, render, scan_lines};
    use super::*;
    use crate::kit::theme::th;

    fn folder(path: &str) -> Folder {
        Folder {
            path: path.to_string(),
            name: String::new(),
            named_by_user: false,
            committed: false,
            check: FolderCheck::Pending,
            canonical: None,
            nested_in: None,
        }
    }

    #[test]
    fn a_401_ping_parks_the_wizard_as_already_set_up() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.apply(Done::Ping(Err(ApiError::Unauthorized)));
        let (note, _) = wizard.note.clone().expect("a note");
        assert!(note.contains("already set up"), "{note}");
        assert!(note.contains("admin panel"), "{note}");
        // Anything else stays the connectivity story.
        wizard.apply(Done::Ping(Err(ApiError::Network("refused".into()))));
        let (note, _) = wizard.note.clone().expect("a note");
        assert!(note.contains("could not reach the server"), "{note}");
    }

    #[test]
    fn each_surface_names_its_window() {
        // Window chrome, not wizard copy: English on purpose, and stable
        // for anyone scripting against window titles.
        assert_eq!(session_title(false), "mStream Setup");
        assert_eq!(session_title(true), "mStream Quick Connect");
    }

    #[test]
    fn no_row_is_selected_until_the_arrows_say_so() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.add_folder("/tmp/a".to_string());
        wizard.add_folder("/tmp/b".to_string());
        // Adding reveals (scroll target) but never selects.
        assert_eq!(wizard.sel, None);
        assert_eq!(wizard.reveal, Some(1));
        // A mouse rename never selects either.
        wizard.act(Act::RenameFolder(0));
        assert!(wizard.editing.as_ref().is_some_and(|(row, _)| *row == 0));
        assert_eq!(wizard.sel, None);
        wizard.finish_rename();
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        // The keyboard picks the cursor up from either end…
        handle_key(&mut wizard, key(KeyCode::Down));
        assert_eq!(wizard.sel, Some(0));
        handle_key(&mut wizard, key(KeyCode::Down));
        assert_eq!(wizard.sel, Some(1));
        // …and Esc stows it again.
        handle_key(&mut wizard, key(KeyCode::Esc));
        assert_eq!(wizard.sel, None);
        handle_key(&mut wizard, key(KeyCode::Up));
        assert_eq!(wizard.sel, Some(1), "up starts from the bottom");
        // r removes the row under the cursor; without one it's a no-op.
        handle_key(&mut wizard, key(KeyCode::Esc));
        handle_key(&mut wizard, key(KeyCode::Char('r')));
        assert_eq!(wizard.folders.len(), 2);
        handle_key(&mut wizard, key(KeyCode::Down));
        handle_key(&mut wizard, key(KeyCode::Char('r')));
        assert_eq!(wizard.folders.len(), 1);
    }

    #[test]
    fn removing_shifts_the_cursor_and_a_rename_in_progress() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        for p in ["/tmp/a", "/tmp/b", "/tmp/c"] {
            wizard.add_folder(p.to_string());
        }
        wizard.sel = Some(2);
        wizard.editing = Some((2, "draft".into()));
        wizard.remove_at(0);
        assert_eq!(wizard.sel, Some(1), "cursor follows its row left");
        assert_eq!(wizard.editing.as_ref().map(|(r, _)| *r), Some(1));
        // Removing the edited row cancels the edit.
        wizard.remove_at(1);
        assert!(wizard.editing.is_none());
    }

    /// Two idle reports in a row and the scan poll backs off from a second
    /// and a half to a minute; news of a scan, or a commit that gives the
    /// server one, brings it back (performance audit #116).
    #[test]
    fn the_scan_poll_backs_off_once_the_server_is_idle_and_a_commit_rearms_it() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.screen = Screen::Extras;
        let due_after = |w: &mut Wizard, ago: Duration| {
            w.last_poll = Instant::now() - ago;
            w.poll_due()
        };
        let brisk = PROGRESS_EVERY + Duration::from_millis(10);
        let idle = || Done::Progress(Ok(ProgressReport::Idle));
        assert!(due_after(&mut wizard, brisk), "a scan may be starting: every second and a half");

        wizard.apply(idle());
        assert!(due_after(&mut wizard, brisk), "one idle between the files and the passes is not the end");
        wizard.apply(Done::Progress(Ok(ProgressReport::Files(Vec::new()))));
        assert!(!due_after(&mut wizard, brisk), "idle twice in a row: backed off");
        assert!(due_after(&mut wizard, PROGRESS_IDLE_EVERY), "but not stopped");

        wizard.apply(Done::Progress(Ok(ProgressReport::Enrichment {
            pass: "waveform".into(),
            attempted: 1,
            total: None,
            more: false,
        })));
        assert!(due_after(&mut wizard, brisk), "news of a pass: brisk again");

        wizard.apply(idle());
        wizard.apply(idle());
        assert!(!due_after(&mut wizard, brisk));
        wizard.apply(Done::Progress(Err(crate::api::ApiError::Config("net".into()))));
        assert!(!due_after(&mut wizard, brisk), "a hiccup is no news either way");
        wizard.apply(Done::FoldersCommitted { committed: Vec::new(), error: None });
        assert!(due_after(&mut wizard, brisk), "new folders: brisk again");

        wizard.apply(idle());
        wizard.apply(idle());
        wizard.apply(Done::ExtrasCommitted { applied: Vec::new(), error: None });
        assert!(due_after(&mut wizard, brisk), "an extra switched on queues passes: brisk again");

        wizard.screen = Screen::Folders;
        assert!(!due_after(&mut wizard, PROGRESS_IDLE_EVERY), "never on the folders screen");
    }

    #[test]
    fn the_scan_widget_renders_every_progress_shape() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        let row = |vpath: &str, pct: Option<u32>, scanned: u64| crate::api::types::ScanProgressRow {
            vpath: vpath.to_string(),
            pct,
            scanned,
        };
        let widget = |w: &Wizard| w.scan.clone().expect("scan news");
        // The file scan with an estimate: step, bar+pct, counts — three
        // lines exactly, in that order.
        wizard.apply(Done::Progress(Ok(ProgressReport::Files(vec![row("media", Some(44), 1204)]))));
        let scan = widget(&wizard);
        assert_eq!(scan.step, "Scanning media");
        assert_eq!(scan.pct, Some(44));
        assert_eq!(scan.detail, "1204 tracks so far");
        let lines = scan_lines(&scan);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].spans[0].content, "Scanning media");
        assert_eq!(lines[1].spans[0].content, g("▰", "■").repeat(4));
        assert_eq!(lines[1].spans[1].content, g("▱", "·").repeat(6));
        assert_eq!(lines[1].spans[2].content, " 44%");
        assert_eq!(lines[2].spans[0].content, "1204 tracks so far");
        // A second library behind it earns the queued suffix.
        wizard.apply(Done::Progress(Ok(ProgressReport::Files(vec![
            row("media", Some(76), 2261),
            row("audiobooks", None, 4),
        ]))));
        assert_eq!(widget(&wizard).detail, "2261 tracks so far, more queued");
        // No estimate: an all-dim bar line, no percentage.
        wizard.apply(Done::Progress(Ok(ProgressReport::Files(vec![row("audiobooks", None, 141)]))));
        let scan = widget(&wizard);
        assert_eq!(scan.step, "Scanning audiobooks");
        assert_eq!(scan.pct, None);
        let lines = scan_lines(&scan);
        assert_eq!(lines[1].spans[0].content, g("▱", "·").repeat(10));
        assert_eq!(lines[1].spans.len(), 1, "no percentage without an estimate");
        // The file scan drains into the enrichment passes: the step line
        // names the pass, the sibling earns the suffix…
        wizard.apply(Done::Progress(Ok(ProgressReport::Enrichment {
            pass: "waveform".to_string(),
            attempted: 210,
            total: Some(300),
            more: true,
        })));
        let scan = widget(&wizard);
        assert_eq!(scan.step, "Generating waveforms");
        assert_eq!(scan.pct, Some(70));
        assert_eq!(scan.detail, "210 of 300, more queued");
        // …a total-less pass keeps its counts on line three…
        wizard.apply(Done::Progress(Ok(ProgressReport::Enrichment {
            pass: "albumart".to_string(),
            attempted: 57,
            total: None,
            more: false,
        })));
        let scan = widget(&wizard);
        assert_eq!(scan.step, "Downloading album art");
        assert_eq!(scan.pct, None);
        assert_eq!(scan.detail, "57 so far");
        // …an unknown future pass shows its wire name rather than nothing.
        assert_eq!(enrichment_name("essentia2"), "essentia2");
        // Idle means done — full bar, empty detail.
        wizard.apply(Done::Progress(Ok(ProgressReport::Idle)));
        let scan = widget(&wizard);
        assert_eq!(scan.step, "Library scan complete.");
        assert_eq!(scan.pct, Some(100));
        assert_eq!(scan_lines(&scan)[1].spans[0].content, g("▰", "■").repeat(10));
        // A poll hiccup never marks the page — the last state stands.
        wizard.apply(Done::Progress(Err(crate::api::ApiError::Config("net".into()))));
        assert_eq!(widget(&wizard).step, "Library scan complete.");
    }

    #[test]
    fn long_paths_keep_their_leaf_and_carry_the_full_path_in_the_tip() {
        // Fits: untouched, no clip.
        assert_eq!(ellipsize_path_start("/music", 10), ("/music".to_string(), false));
        // Overflows: leading …, the tail survives, width is exact.
        let (shown, clipped) = ellipsize_path_start("/home/anna/Music/Favorites", 12);
        assert!(clipped);
        assert_eq!(shown.chars().count(), 12);
        assert!(shown.starts_with(g("…", "»")));
        assert!(shown.ends_with("c/Favorites"), "{shown}");
        // Degenerate width never panics.
        assert_eq!(ellipsize_path_start("/x", 0).0, "/x");
        // Cells, not characters: a Japanese leaf is two a character, and
        // the tail stops at a whole grapheme within the cell.
        let (shown, clipped) = ellipsize_path_start("/home/anna/音楽/お気に入り", 12);
        assert!(clipped);
        assert!(crate::kit::width(&shown) <= 12, "{shown}");
        assert!(shown.ends_with("/お気に入り"), "the leaf survives: {shown}");
        assert_eq!(ellipsize_path_start("/音楽", 5), ("/音楽".to_string(), false));
        // The tooltip pairing: a spaceless path hard-wraps at the tip
        // width instead of clipping, and the THREE-line cap holds however
        // long the path gets. The cap is the path tip's policy alone —
        // wrap_tip itself is uncapped, so a longer text keeps all its
        // lines (future tips may need them).
        let long = format!("/very{}/leaf", "/deep".repeat(60));
        let (tip, clipped) = ellipsize_path_start(&long, crate::kit::TIP_WRAP * 3);
        assert!(clipped);
        let lines = crate::kit::wrap_tip(&tip);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines.iter().all(|l| l.chars().count() <= crate::kit::TIP_WRAP));
        assert!(lines[2].ends_with("/leaf"), "the leaf survives: {lines:?}");
        assert_eq!(crate::kit::wrap_tip(&long).len(), 8, "the kit itself never caps");
        // And ordinary sentence tips still word-wrap as before.
        let prose = crate::kit::wrap_tip("Add or adjust folders — nothing is lost");
        assert_eq!(prose.len(), 1);
    }

    #[test]
    fn a_single_folder_is_simply_media() {
        let mut folders = vec![folder("/Users/anna/Music")];
        sync_names(&mut folders, &[]);
        assert_eq!(folders[0].name, "media");
    }

    #[test]
    fn several_folders_get_basename_names_and_the_first_loses_media() {
        let mut folders = vec![folder("/Users/anna/Music")];
        sync_names(&mut folders, &[]);
        folders.push(folder("/Volumes/NAS/Audiobooks"));
        sync_names(&mut folders, &[]);
        assert_eq!(folders[0].name, "music");
        assert_eq!(folders[1].name, "audiobooks");
    }

    #[test]
    fn removing_back_to_one_returns_to_media() {
        let mut folders = vec![folder("/a/Music"), folder("/b/Audiobooks")];
        sync_names(&mut folders, &[]);
        folders.remove(1);
        sync_names(&mut folders, &[]);
        assert_eq!(folders[0].name, "media");
    }

    /// Guards the process-global locale for the tests that assert its
    /// strings. Nothing in the parallel run switches it now — a test in
    /// another language runs in a process of its own ([`in_own_process`]) —
    /// so the tests that read English share it (`read`: every `english()`
    /// guard, and [`in_locale`]) and run side by side; as a Mutex it ran
    /// all of them one at a time, the unit suite's longest chain. A test
    /// that switches the locale by hand takes it whole (`write`) and waits
    /// them out: the backstop. Not re-entrant: a test takes it once
    /// (through one `english()` / `in_locale` guard), and before
    /// `config::testing::Scratch`, never after, or the two locks can deadlock
    /// against the tests that take them in that order.
    pub(crate) static LOCALE_LOCK: std::sync::RwLock<()> = std::sync::RwLock::new(());

    /// LOCALE_LOCK held with the process-wide locale set to `code` (the
    /// rooms read their labels through `t!` with no locale passed): English
    /// in the parallel run, any language in a process of its own. Dropping
    /// it puts English back before the lock is let go, a failed assertion's
    /// unwind included, so the language never leaks into the next test to
    /// take the lock; the rooms' `english()` guards set English anyway.
    pub(crate) struct LocaleGuard {
        _lock: std::sync::RwLockReadGuard<'static, ()>,
    }

    impl Drop for LocaleGuard {
        fn drop(&mut self) {
            rust_i18n::set_locale("en");
        }
    }

    pub(crate) fn in_locale(code: &str) -> LocaleGuard {
        assert!(
            code == "en" || std::env::var_os(OWN_LOCALE).is_some(),
            "{code} in the parallel run would draw every test beside this one in it: use in_own_process",
        );
        let lock = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        rust_i18n::set_locale(code);
        crate::kit::theme::pin_modern_terminal();
        LocaleGuard { _lock: lock }
    }

    /// Names the language of a process [`in_own_process`] started.
    const OWN_LOCALE: &str = "MSTREAM_TEST_LOCALE";

    /// For a test in another language, or one that switches language: the
    /// locale is the whole process's, so switched under the parallel run
    /// it would draw every test running beside this one in that language.
    /// In the normal run this runs the calling test again once per code,
    /// each in a process of its own — this test binary, that test alone,
    /// the code in the environment — checks each passed, and answers None:
    /// the caller returns. The codes run side by side, [`ONE_PROCESS`] at a
    /// time across every caller: one after another, ten languages made the
    /// longest of these tests the unit suite's long pole. In one of those
    /// processes it sets that process's code, pins the modern glyphs as
    /// [`in_locale`] does, and answers it; alone there, the test may switch
    /// again.
    pub(crate) fn in_own_process(codes: &[&'static str]) -> Option<&'static str> {
        if let Ok(named) = std::env::var(OWN_LOCALE) {
            let code = codes.iter().copied().find(|code| *code == named);
            let code = code.unwrap_or_else(|| panic!("{named} is none of {codes:?}"));
            rust_i18n::set_locale(code);
            crate::kit::theme::pin_modern_terminal();
            return Some(code);
        }
        // libtest runs each test on a thread named after it, in full.
        let test = std::thread::current().name().filter(|name| *name != "main").expect("a test's thread").to_string();
        let exe = std::env::current_exe().expect("the test binary");
        let runs: Vec<_> = std::thread::scope(|scope| {
            let runs: Vec<_> = codes
                .iter()
                .map(|code| {
                    let (exe, test) = (&exe, &test);
                    scope.spawn(move || {
                        let _turn = ONE_PROCESS.take();
                        std::process::Command::new(exe)
                            .args(["--exact", test, "--include-ignored"])
                            .env(OWN_LOCALE, code)
                            .output()
                            .expect("the test binary runs again")
                    })
                })
                .collect();
            runs.into_iter().map(|run| run.join().expect("the test binary runs again")).collect()
        });
        for (code, out) in codes.iter().zip(runs) {
            let (said, err) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && said.contains("1 passed"), "{test} in {code}:\n{said}{err}");
        }
        None
    }

    /// The processes [`in_own_process`] has running at once, its callers
    /// together: one a core, so every-locale tests side by side never bury
    /// the suite's own threads.
    static ONE_PROCESS: Turns = Turns::new();

    struct Turns {
        running: std::sync::Mutex<usize>,
        freed: std::sync::Condvar,
    }

    /// A turn of [`Turns`], given back on drop — a panic's unwind included.
    struct Turn(&'static Turns);

    impl Turns {
        const fn new() -> Turns {
            Turns { running: std::sync::Mutex::new(0), freed: std::sync::Condvar::new() }
        }

        fn take(&'static self) -> Turn {
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            let running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            let mut running = self.freed.wait_while(running, |n| *n >= cores).unwrap_or_else(|e| e.into_inner());
            *running += 1;
            Turn(self)
        }
    }

    impl Drop for Turn {
        fn drop(&mut self) {
            *self.0.running.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
            self.0.freed.notify_one();
        }
    }

    #[test]
    fn every_locale_mirrors_the_english_keys_and_placeholders() {
        let files: [(&str, &str); 10] = [
            ("en", include_str!("../../locales/en.yml")),
            ("de", include_str!("../../locales/de.yml")),
            ("es", include_str!("../../locales/es.yml")),
            ("fr", include_str!("../../locales/fr.yml")),
            ("it", include_str!("../../locales/it.yml")),
            ("ja", include_str!("../../locales/ja.yml")),
            ("pl", include_str!("../../locales/pl.yml")),
            ("pt", include_str!("../../locales/pt.yml")),
            ("ru", include_str!("../../locales/ru.yml")),
            ("zh", include_str!("../../locales/zh.yml")),
        ];
        fn leaves(prefix: &str, v: &serde_yaml::Value, out: &mut Vec<(String, String)>) {
            match v {
                serde_yaml::Value::Mapping(m) => {
                    for (k, v) in m {
                        let k = k.as_str().expect("string keys");
                        let key =
                            if prefix.is_empty() { k.to_string() } else { format!("{prefix}.{k}") };
                        leaves(&key, v, out);
                    }
                }
                other => out.push((
                    prefix.to_string(),
                    other.as_str().expect("string leaves").to_string(),
                )),
            }
        }
        let mut sets = Vec::new();
        for (code, body) in files {
            let parsed: serde_yaml::Value = serde_yaml::from_str(body).expect(code);
            let mut out = Vec::new();
            leaves("", &parsed, &mut out);
            for (key, text) in &out {
                assert!(!text.trim().is_empty(), "{code}: {key} is empty");
            }
            sets.push((code, out));
        }
        let (_, en) = &sets[0];
        let en_keys: std::collections::BTreeMap<&str, &str> =
            en.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        // The languages the app offers are exactly the files on disk.
        assert_eq!(LANGS.len(), sets.len());
        for (code, entries) in &sets[1..] {
            let keys: std::collections::BTreeSet<&str> =
                entries.iter().map(|(k, _)| k.as_str()).collect();
            let want: std::collections::BTreeSet<&str> = en_keys.keys().copied().collect();
            assert_eq!(keys, want, "{code}: key set differs from en");
            // Placeholders must survive translation, name for name.
            for (key, text) in entries.iter() {
                let holes = |s: &str| {
                    let mut found: Vec<String> = Vec::new();
                    let mut rest = s;
                    while let Some(i) = rest.find("%{") {
                        let tail = &rest[i + 2..];
                        let end = tail.find('}').expect("closed placeholder");
                        found.push(tail[..end].to_string());
                        rest = &tail[end..];
                    }
                    found.sort();
                    found
                };
                assert_eq!(
                    holes(text),
                    holes(en_keys[key.as_str()]),
                    "{code}: {key} placeholder mismatch"
                );
            }
        }
    }

    /// The ten locale files, for the tests that measure strings rather
    /// than mirror keys.
    const LOCALE_FILES: [(&str, &str); 10] = [
        ("en", include_str!("../../locales/en.yml")),
        ("de", include_str!("../../locales/de.yml")),
        ("es", include_str!("../../locales/es.yml")),
        ("fr", include_str!("../../locales/fr.yml")),
        ("it", include_str!("../../locales/it.yml")),
        ("ja", include_str!("../../locales/ja.yml")),
        ("pl", include_str!("../../locales/pl.yml")),
        ("pt", include_str!("../../locales/pt.yml")),
        ("ru", include_str!("../../locales/ru.yml")),
        ("zh", include_str!("../../locales/zh.yml")),
    ];

    /// One dotted key's string in a parsed locale file.
    fn locale_text(parsed: &serde_yaml::Value, code: &str, key: &str) -> String {
        let mut node = parsed;
        for part in key.split('.') {
            node = node.get(part).unwrap_or_else(|| panic!("{code}: {key} is missing"));
        }
        node.as_str().unwrap_or_else(|| panic!("{code}: {key} is not a string")).to_string()
    }

    /// A warning's mark is put on where it is drawn (`kit::warned`), so no
    /// language's words may bring one: it would be drawn twice. Six of them
    /// brought another, a dash or a bullet, and they are warnings.
    #[test]
    fn no_language_file_holds_a_warnings_mark() {
        for (code, body) in LOCALE_FILES {
            let parsed: serde_yaml::Value = serde_yaml::from_str(body).expect(code);
            let mut nodes = vec![&parsed];
            while let Some(node) = nodes.pop() {
                match node {
                    serde_yaml::Value::Mapping(keys) => nodes.extend(keys.values()),
                    other => {
                        let text = other.as_str().expect("string leaves");
                        assert!(!text.starts_with(['!', '！']), "{code}: {text}");
                    }
                }
            }
            let dashed = ["skip_modal.minus_control", "skip_modal.minus_qc", "admin.name_permanent_1", "admin.remove_users", "admin.remove_tracks"];
            for key in dashed {
                let text = locale_text(&parsed, code, key);
                assert!(!text.starts_with('−'), "{code}: {key}: {text}");
            }
            // The other words that start with a bullet are states.
            let text = locale_text(&parsed, code, "sta.noapi_state");
            assert!(!text.starts_with('•'), "{code}: {text}");
        }
    }

    #[test]
    fn the_admin_footer_lines_fit_ninety_nine_cells_in_every_locale() {
        // The footer is drawn from x 1 and PLAN.md promises hints under a
        // hundred cells, so every line the Admin tab can put there — and the
        // Library's base line, which gained `M` with it — must fit 99. The
        // hallway line with the focus tail stands in for the longest
        // combination the host appends to a room's own hint.
        for (code, body) in LOCALE_FILES {
            let parsed: serde_yaml::Value = serde_yaml::from_str(body).expect(code);
            let text = |key: &str| locale_text(&parsed, code, key);
            let tail = format!(
                "{} · {} · {}",
                text("gui.admin.tips_hall"),
                text("gui.admin.tips_focus"),
                text("gui.admin.tips_log_key")
            );
            let lines = [
                ("gui.tips.base", text("gui.tips.base")),
                ("gui.admin.tips_hall", text("gui.admin.tips_hall")),
                ("gui.admin.tips_log", text("gui.admin.tips_log")),
                ("gui.admin.tips_hall with the focus tail", tail),
            ];
            for (key, line) in lines {
                let cells = crate::kit::width(&line);
                assert!(cells <= 99, "{code}: {key} is {cells} cells: {line}");
            }
            // The log has no level to choose since 2026-10-02, so its
            // line names no Enter, in any locale's word for the key.
            let log = text("gui.admin.tips_log");
            assert!(!["Enter", "Entrée", "Invio"].iter().any(|key| log.contains(key)), "{code}: {log}");
        }
    }

    #[test]
    fn the_mp3_player_tabs_footer_lines_fit_ninety_nine_cells_in_every_locale() {
        // The MP3 Player tab's footer is drawn from x 1 (mp3-player-screen
        // contract, clause 15). The page fits its hint in 99 cells by
        // dropping its lesser keys, but what never gives way must fit
        // together: the write's warning with the keys after it, each gate's
        // keys, the card's switch, primary, Details and way back, and the
        // Advanced options sheet's Enter and Esc in each of its states
        // (clause 34). And the way back reads as the Stats tab's, in each
        // locale's own words for Esc and the Library.
        for (code, body) in LOCALE_FILES {
            let parsed: serde_yaml::Value = serde_yaml::from_str(body).expect(code);
            let text = |key: &str| locale_text(&parsed, code, &format!("dev.{key}"));
            // The longest short port name the page says (listen::label_for).
            let port = |key: &str| text(key).replace("%{port}", "cu.usbmodem14101");
            let switch = |key: &str| format!("←→ {}", text(key));
            let enters = [
                "hint_enter_update",
                "hint_enter_install",
                "hint_enter_read",
                "hint_enter_retry",
                "hint_enter_write",
                "hint_enter_back",
                "hint_enter_dio",
            ];
            let gates = [
                "hint_gate_update",
                "hint_gate_install",
                "hint_gate_again",
                "hint_gate_back",
                "hint_gate_all",
                "hint_gate_write",
                "hint_gate_erase_update",
                "hint_gate_erase_write",
            ];
            let mut lines = vec![
                vec![port("hint_working_port"), switch("hint_look"), text("hint_details")],
                vec![text("hint_working"), text("hint_details")],
                vec![text("hint_help"), text("hint_library")],
            ];
            for enter in enters {
                lines.push(vec![switch("hint_player"), text(enter), text("hint_details"), text("hint_library")]);
            }
            for gate in gates {
                lines.push(vec![text(gate), text("hint_gate_erase"), text("hint_gate_cancel")]);
            }
            // The sheet's Enter and Esc never give way, and the console's tips
            // row is 68 cells: they fit there together.
            let sheet = [
                ["hint_sheet_apply", "hint_sheet_close"],
                ["hint_sheet_open", "hint_sheet_close"],
                ["hint_sheet_defaults", "hint_sheet_close"],
                ["hint_list_pick", "hint_list_close"],
                ["hint_field_read", "hint_field_back"],
            ];
            for keys in sheet {
                let line = keys.map(|key| text(key)).join(" · ");
                let cells = crate::kit::width(&line);
                assert!(cells <= 68, "{code}: the sheet's {cells} cells: {line}");
            }
            let back = locale_text(&parsed, code, "gui.tips.stats_back");
            assert_eq!(text("hint_library"), back, "{code}: the way back reads as the Stats tab's");
        }
    }

    #[test]
    fn the_mp3_player_cards_labels_leave_a_gap_in_their_column_in_every_locale() {
        // The card's labels stand in a 14-cell column before the values
        // (src/device/page/cells.rs, LABEL_W): 13 cells at most, so one is left
        // between a label and its value.
        let labels = [
            "label_firmware",
            "sd_card",
            "board",
            "port",
            "on_board",
            "label_player",
            "label_card_fact",
            "label_written",
            // The Card view's labels and its Details' (clauses 44, 59), and
            // the Settings sheet's rows (clause 60), stand in the same column.
            "card.label_holds",
            "card.label_space",
            "card.label_last",
            "card.label_next",
            "card.label_converts",
            "card.label_set",
            "card.label_syncing",
            "card.label_now",
            "card.label_plays",
            "card.label_check",
            "card.label_format",
            "card.label_server",
            "card.fact_drive",
            "card.fact_removes",
            "card.fact_skipped",
            "card.board_clock",
            "card.grp_from",
            "card.row_convert",
            "card.row_into",
            "card.row_removals",
            "card.row_covers",
            "card.row_autodj",
            "card.row_for",
            "card.row_name",
            "card.row_player",
            "card.row_budget",
        ];
        for (code, body) in LOCALE_FILES {
            let parsed: serde_yaml::Value = serde_yaml::from_str(body).expect(code);
            for key in labels {
                let label = locale_text(&parsed, code, &format!("dev.{key}"));
                let cells = crate::kit::width(&label);
                assert!(cells <= 13, "{code}: dev.{key} is {cells} cells: {label}");
            }
        }
    }

    #[test]
    fn the_hallway_labels_fit_their_column_in_every_locale() {
        // A room label is drawn at x 3 and a group label at x 1, both
        // stopping before the hallway's rule at x 16.
        let rooms = [
            "room_libraries",
            "room_users",
            "room_backups",
            "room_discovery",
            "room_federation",
            "room_torrents",
            "room_log",
        ];
        let groups = ["group_server", "group_network", "group_watch"];
        for (code, body) in LOCALE_FILES {
            let parsed: serde_yaml::Value = serde_yaml::from_str(body).expect(code);
            for (names, room) in [(&rooms[..], true), (&groups[..], false)] {
                let limit = if room { 13 } else { 15 };
                for name in names {
                    let label = locale_text(&parsed, code, &format!("gui.admin.{name}"));
                    let cells = crate::kit::width(&label);
                    assert!(cells <= limit, "{code}: gui.admin.{name} is {cells} cells: {label}");
                }
            }
        }
    }

    #[test]
    fn the_admin_logs_notes_naming_a_file_end_with_the_path_in_every_locale() {
        // The GUI's note clips the path at its front to the cells left
        // after the words (src/gui/server_log.rs), which only keeps the
        // words whole and the file's name in sight while the path comes
        // last.
        let keys = ["saved", "saved_lines", "saved_no_files", "file_at", "show_failed"];
        for (code, body) in LOCALE_FILES {
            let parsed: serde_yaml::Value = serde_yaml::from_str(body).expect(code);
            for key in keys {
                let text = locale_text(&parsed, code, &format!("gui.admin.log.{key}"));
                assert!(text.ends_with("%{path}"), "{code}: gui.admin.log.{key} ends elsewhere: {text}");
            }
        }
    }

    #[test]
    fn peer_recs_tips_fit_the_footer_in_every_locale() {
        // The Peer recs room's tips are drawn from x 1 at the 100-column
        // floor, as Discover's are (TIPS_MAX in src/gui/discover.rs), so
        // each line must fit 99 cells on its own (peer-recs contract §1.13).
        // The GUI's tips name only keys that work, so each line also keeps
        // its own keys in every language: the stowed lines name R, never
        // Discover's G, and the held row without a preview names neither l
        // nor L (the plan's D21).
        let tips: [(&str, &[&str], &[&str]); 6] = [
            ("peer_recs", &["↓", "←", "w", "e", "R"], &["G"]),
            ("peer_recs_empty", &["↓", "←", "w", "e", "R"], &["G"]),
            ("peer_recs_tabs", &["←"], &["l", "L", "y"]),
            ("peer_recs_row", &["l", "L", "y"], &["G"]),
            ("peer_recs_row_plain", &["y"], &["l", "L"]),
            ("peer_recs_clip", &["n", "x"], &["l", "L"]),
        ];
        for (code, body) in LOCALE_FILES {
            let parsed: serde_yaml::Value = serde_yaml::from_str(body).expect(code);
            for (key, named, never) in tips {
                let line = locale_text(&parsed, code, &format!("gui.tips.{key}"));
                let cells = crate::kit::width(&line);
                assert!(cells <= 99, "{code}: gui.tips.{key} is {cells} cells: {line}");
                // A part's key is its first word: `l preview`, `← → peers`.
                let keys: Vec<&str> =
                    line.split(" · ").filter_map(|part| part.split(' ').next()).collect();
                for want in named {
                    assert!(keys.contains(want), "{code}: gui.tips.{key} lost its {want}: {line}");
                }
                for gone in never {
                    assert!(!keys.contains(gone), "{code}: gui.tips.{key} names {gone}: {line}");
                }
            }
        }
    }

    #[test]
    fn peer_recs_labels_fit_in_every_locale() {
        // The nav row's label stands in the nav's 12 cells (x 3 to 14), as
        // every room's does, and is the header's narrow name too. The first
        // tab's label holds to the tab labels' 12 cells (peer-recs contract
        // §1.13), and the band's button, drawn `[ get it ]` in the kit's
        // bracketed form, keeps to 16 cells (§1.8), so the band's text keeps
        // its room.
        for (code, body) in LOCALE_FILES {
            let parsed: serde_yaml::Value = serde_yaml::from_str(body).expect(code);
            let text = |key: &str| locale_text(&parsed, code, key);
            for key in ["gui.nav.peer_recs", "gui.peer_recs.all"] {
                let label = text(key);
                let cells = crate::kit::width(&label);
                let fits = !label.trim().is_empty() && cells <= 12;
                assert!(fits, "{code}: {key} is {cells} cells: {label}");
            }
            let button = format!("[ {} ]", text("gui.peer_recs.get_it_band"));
            let cells = crate::kit::width(&button);
            assert!(cells <= 16, "{code}: the band's {button} is {cells} cells");
            // The tab states keep the peer's label in them, so a locale may
            // put it anywhere and the try-again tab still splits at it.
            for state in ["tab_adding", "tab_no_room", "tab_try_again"] {
                let line = text(&format!("gui.peer_recs.{state}"));
                let holes = line.matches("%{peer}").count();
                assert_eq!(holes, 1, "{code}: gui.peer_recs.{state}: {line}");
                let words = line.replace("%{peer}", "");
                assert!(crate::kit::width(words.trim()) > 0, "{code}: gui.peer_recs.{state} has no words");
            }
        }
    }

    /// A library's name is never changed on the server, so the two lines
    /// about that send nobody anywhere for it: they named the admin panel,
    /// which has no way to do it. It can remove a folder, and that line says
    /// so.
    #[test]
    fn no_language_sends_the_user_to_the_admin_panel_for_another_name() {
        let panel = |text: &str| ["admin", "ammin", "админ", "管理"].iter().any(|word| text.to_lowercase().contains(*word));
        for (code, body) in LOCALE_FILES {
            let parsed: serde_yaml::Value = serde_yaml::from_str(body).expect(code);
            for key in ["note.committed_rename", "note.committed_renamed"] {
                let text = locale_text(&parsed, code, key);
                assert!(!panel(&text), "{code}: {key}: {text}");
            }
            let remove = locale_text(&parsed, code, "note.committed_remove");
            assert!(panel(&remove), "{code}: the panel is named, in a word looked for here: {remove}");
        }
    }

    #[test]
    fn the_boot_language_prefers_env_then_system_then_english() {
        assert_eq!(detect_lang(None, None), 0);
        assert_eq!(detect_lang(None, Some("de-DE".into())), 1);
        assert_eq!(detect_lang(None, Some("pt_BR.UTF-8".into())), 7);
        assert_eq!(detect_lang(None, Some("zh-Hans-CN".into())), 9);
        assert_eq!(detect_lang(None, Some("ko-KR".into())), 0, "unsupported falls to English");
        assert_eq!(detect_lang(Some("ja".into()), Some("de-DE".into())), 5, "env outranks system");
        assert_eq!(detect_lang(Some("nope".into()), Some("ru".into())), 8, "bad env falls through");
    }

    #[test]
    fn the_done_layout_is_decided_by_capability_not_data() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        assert!(!wizard.done_two_column(), "no pixels, no columns");
        // Pixels mean columns from the FIRST frame, before any Quick
        // Connect data arrives — deciding on the data painted one
        // stacked, unstyled frame and then reflowed the page.
        wizard.graphics =
            crate::tui::graphics::Graphics::forced(ratatui_image::picker::ProtocolType::Kitty);
        assert!(wizard.qr.is_none() && wizard.qr_art.is_none());
        assert!(wizard.done_two_column());
        // A terminal's protocol is one arm of the gate by itself, with no
        // host behind it (a window's host is the other, proven where the
        // window's own Graphics exists), and adopting it gives the
        // wordmark a fork on the same answer.
        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        let kitty = ratatui_image::picker::ProtocolType::Kitty;
        wizard.adopt_graphics(crate::tui::graphics::Graphics::forced(kitty));
        assert!(!wizard.graphics.is_hosted());
        assert!(wizard.done_two_column());
        assert_eq!(wizard.logo_gfx.protocol(), Some("kitty"), "the wordmark's fork answers alike");
        assert_eq!(
            wizard.logo_art.is_some(),
            th().ground_rgb.is_some(),
            "a wordmark wherever there is a ground to flatten it onto"
        );
        // Nothing that draws pixels: one column, and no wordmark built.
        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        wizard.adopt_graphics(crate::tui::graphics::Graphics::disabled());
        assert!(!wizard.done_two_column());
        assert!(wizard.logo_art.is_none() && wizard.logo_gfx.protocol().is_none());
    }

    /// The text of the cells from `x` up to `end` on row `y`, a wide
    /// character's hidden cell left out.
    pub(crate) fn cells_text(buf: &ratatui::buffer::Buffer, y: u16, x: u16, end: u16) -> String {
        let (mut text, mut x) = (String::new(), x);
        while x < end {
            let symbol = buf[(x, y)].symbol();
            text.push_str(symbol);
            x += (kit::width(symbol) as u16).max(1);
        }
        text
    }

    #[test]
    fn the_language_selector_lists_switches_and_confesses() {
        // It switches the language, so in a process of its own.
        let Some(_) = in_own_process(&["en"]) else { return };
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        // l opens the picker with the current language under the cursor.
        handle_key(&mut wizard, key(KeyCode::Char('l')));
        assert!(matches!(wizard.modal, Modal::Language(0)));
        // Arrows move, Enter chooses; German is machine-translated and
        // says so in German.
        handle_key(&mut wizard, key(KeyCode::Down));
        handle_key(&mut wizard, key(KeyCode::Enter));
        assert!(matches!(wizard.modal, Modal::None));
        assert_eq!(wizard.lang, 1);
        let note = wizard.note.clone().expect("the machine-translation note").0;
        assert!(note.contains("maschinell"), "{note}");
        // Back to English: no confession needed.
        wizard.set_language(0);
        assert!(wizard.note.is_none());
        assert_eq!(rust_i18n::locale().to_string(), "en");
        // Spot checks without touching the global locale: every language
        // renders the add-card in its own words.
        assert_eq!(t!("folders.add_card", locale = "de"), "Musikordner hinzufügen");
        assert_eq!(t!("folders.add_card", locale = "ja"), "音楽フォルダーを追加");
        assert_ne!(t!("lang.machine_note", locale = "ru"), t!("lang.machine_note", locale = "en"));
    }

    #[test]
    fn the_logo_picture_flattens_onto_the_ground() {
        let art = logo_art((0x12, 0x13, 0x1c)).expect("a picture");
        let img = image::load_from_memory(art.source()).expect("its source decodes");
        assert_eq!((img.width(), img.height()), (1224, 306));
        let rgb = img.to_rgb8();
        // Transparent corners took the ground color EXACTLY — nothing
        // else may show behind a flattened picture.
        assert_eq!(rgb.get_pixel(0, 0).0, [0x12, 0x13, 0x1c]);
        assert_eq!(rgb.get_pixel(1223, 305).0, [0x12, 0x13, 0x1c]);
        // And the recolored wordmark is actually drawn on it.
        assert!(rgb.pixels().any(|p| p.0[2] > 0xa0), "the wordmark is present");
    }

    #[test]
    fn the_qr_picture_is_a_square_png_with_a_quiet_zone() {
        let art = qr_art("iroh-ticket-abc123").expect("a picture");
        let img = image::load_from_memory(art.source()).expect("its source decodes");
        assert_eq!(img.width(), img.height(), "QR pictures are square");
        // 8 px a module and 4 quiet modules a side — the side length is
        // (modules + 8) * 8 whatever version the ticket needed.
        assert_eq!(img.width() % 8, 0);
        assert!(img.width() >= (21 + 8) * 8, "at least a version-1 code plus quiet zone");
        // Corners sit inside the quiet zone: white, or the scan fails.
        assert_eq!(img.to_luma8().get_pixel(0, 0).0[0], 255);
    }

    #[test]
    fn the_standalone_qr_page_drops_the_wizard_chrome() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.standalone = true;
        wizard.screen = Screen::Done;
        let status = crate::api::types::IrohStatus {
            enabled: true,
            qr: Some("ticket".to_string()),
            ..Default::default()
        };
        wizard.apply(Done::Iroh(Ok(status.clone())));
        assert!(wizard.qr.is_some());
        assert!(wizard.qr_art.is_some(), "the picture rides along with the half-blocks");
        assert_eq!(wizard.queued, None, "no scan-progress polling outside the wizard");
        assert_eq!(footer_hint(&wizard), "↑ ↓ select · Enter open · Esc close");
        // The button list answers to arrows + Enter; under the test seam
        // the note carries the URL instead of popping a browser.
        unsafe { std::env::set_var("MSTREAM_NO_OPEN", "1") };
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        assert_eq!(wizard.done_sel, None, "no button is selected until the arrows say so");
        handle_key(&mut wizard, key(KeyCode::Enter));
        assert!(wizard.note.is_none(), "Enter without a selection does nothing");
        handle_key(&mut wizard, key(KeyCode::Down));
        assert_eq!(wizard.done_sel, Some(0));
        handle_key(&mut wizard, key(KeyCode::Enter));
        let note = wizard.note.clone().expect("a note").0;
        assert!(note.contains("play.google.com"), "Android first: {note}");
        handle_key(&mut wizard, key(KeyCode::Down));
        handle_key(&mut wizard, key(KeyCode::Enter));
        let note = wizard.note.clone().expect("a note").0;
        assert!(note.contains("apps.apple.com"), "iOS second: {note}");
        handle_key(&mut wizard, key(KeyCode::Down));
        handle_key(&mut wizard, key(KeyCode::Enter));
        let note = wizard.note.clone().expect("a note").0;
        assert!(note.contains("/admin"), "admin third: {note}");
        // Up from nothing starts at the bottom; the ends clamp.
        wizard.done_sel = None;
        handle_key(&mut wizard, key(KeyCode::Up));
        assert_eq!(wizard.done_sel, Some(DONE_ACTIONS - 1));
        handle_key(&mut wizard, key(KeyCode::Down));
        assert_eq!(wizard.done_sel, Some(DONE_ACTIONS - 1), "the bottom clamps");
        // Esc closes the page (and the wizard's Done screen alike).
        let key = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert!(matches!(handle_key(&mut wizard, key), Some(Outcome::Quit)));
        // The wizard flavor still polls after the same answer.
        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        wizard.screen = Screen::Done;
        wizard.apply(Done::Iroh(Ok(status)));
        assert_eq!(wizard.queued, Some(Op::PollProgress));
    }

    #[test]
    fn a_reopened_wizard_seeds_server_folders_and_dedups_against_them() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.apply(Done::Ping(Ok(Ok(vec![("media".to_string(), "/srv/music".to_string())]))));
        assert_eq!(wizard.folders.len(), 1);
        assert!(wizard.folders[0].committed, "Continue must skip server rows");
        assert!(wizard.folders[0].named_by_user, "resyncs never rename server rows");
        assert_eq!(wizard.folders[0].name, "media");
        assert_eq!(wizard.pending_validate, vec!["/srv/music".to_string()]);
        assert_eq!(wizard.sel, None, "seeding never grabs the cursor");
        // The reopen bug this guards: a fresh wizard's first new folder used
        // to derive the single-folder name `media` and the server 500'd on
        // the duplicate vpath. With a seeded row the list isn't single, and
        // seeded names join the dedup set.
        wizard.add_folder("/srv/media".to_string());
        assert_eq!(wizard.folders[1].name, "media-2");
        // Re-seeding (same vpath, or same path) never duplicates rows.
        wizard.seed_folders(vec![
            ("media".to_string(), "/srv/music".to_string()),
            ("extra".to_string(), "/srv/extra".to_string()),
        ]);
        assert_eq!(wizard.folders.len(), 3);
        // Continue sends ONLY the new folders to the server.
        wizard.queued = Some(Op::CommitFolders);
        let (tx, rx) = std::sync::mpsc::channel();
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("media-2", "/srv/media")]]);
    }

    /// The server's answer to the first call can come after a folder is
    /// added: a slow server, a busy machine. The new folder, alone in the
    /// list until then, has the name `media` by itself, and that is the
    /// name of nearly every server's first library. The server's row comes
    /// in all the same, and the new one takes another name before anything
    /// is sent.
    #[test]
    fn the_servers_folders_come_late_and_a_new_one_gives_up_their_name() {
        let (mut wizard, tx, rx) = asking();
        wizard.add_folder("/srv/new".to_string());
        assert_eq!(wizard.folders[0].name, "media", "alone in the list");
        wizard.act(Act::ContinueFolders);
        assert!(sent(&mut wizard, &tx, &rx).is_empty(), "it waits for the answer");
        wizard.apply(Done::Ping(Ok(Ok(vec![pair("media", "/srv/music")]))));
        assert_eq!(rows(&wizard), [("new", "/srv/new", false), ("media", "/srv/music", true)]);
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("new", "/srv/new")]]);
    }

    /// A new folder never goes up under a name the server has by the
    /// wizard's own doing. Three ways it did, and the server refused it each
    /// time: the server's row was taken off the list, so the new folder was
    /// alone and `media`; its name was looked at and left as it was, before
    /// or after the server's answer, and counted as one the user wants; the
    /// server has two libraries of one folder, and the second one's name,
    /// which no row has, was free to take.
    #[test]
    fn a_new_folder_never_goes_up_under_a_name_the_server_has() {
        let (mut wizard, tx, rx) = asking();
        wizard.apply(Done::Ping(Ok(Ok(vec![pair("media", "/srv/music")]))));
        wizard.act(Act::RemoveAt(0));
        wizard.add_folder("/srv/new".to_string());
        wizard.act(Act::ContinueFolders);
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("new", "/srv/new")]], "the row is off the list");

        for looked_first in [true, false] {
            let (mut wizard, tx, rx) = asking();
            wizard.add_folder("/srv/new".to_string());
            wizard.act(Act::RenameFolder(0));
            if looked_first {
                type_keys(&mut wizard, &tx, "\r");
            }
            wizard.apply(Done::Ping(Ok(Ok(vec![pair("media", "/srv/music")]))));
            if !looked_first {
                type_keys(&mut wizard, &tx, "\r");
            }
            assert!(wizard.editing.is_none());
            wizard.act(Act::ContinueFolders);
            let went = sent(&mut wizard, &tx, &rx);
            assert_eq!(went, [[pair("new", "/srv/new")]], "the name left as it was, first: {looked_first}");
        }

        let (mut wizard, tx, rx) = asking();
        wizard.apply(Done::Ping(Ok(Ok(vec![pair("media", "/srv/music"), pair("tunes", "/srv/music")]))));
        wizard.add_folder("/home/Tunes".to_string());
        assert_eq!(rows(&wizard), [("media", "/srv/music", true), ("tunes-2", "/home/Tunes", false)]);
        wizard.act(Act::ContinueFolders);
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("tunes-2", "/home/Tunes")]]);
    }

    /// A folder the server has, taken off the list and added again, is the
    /// server's row under the server's name, and Continue sends nothing for
    /// it: under a name that is not taken yet, `music` here, the server
    /// takes the same folder a second time, and scans it twice.
    #[test]
    fn a_servers_folder_taken_off_the_list_and_added_again_is_its_row_as_before() {
        let (mut wizard, tx, rx) = asking();
        wizard.apply(Done::Ping(Ok(Ok(vec![pair("media", "/srv/music")]))));
        wizard.act(Act::RemoveAt(0));
        assert!(wizard.folders.is_empty());
        wizard.add_folder("/srv/music".to_string());
        assert_eq!(rows(&wizard), [("media", "/srv/music", true)]);
        wizard.act(Act::ContinueFolders);
        assert_eq!(sent(&mut wizard, &tx, &rx), [Vec::new()]);
    }

    /// The login is made for every library of the server, each once: the one
    /// whose row was taken off the list and the second one of a folder have
    /// no row, and the new admin could not see them.
    #[test]
    fn the_login_is_made_for_the_servers_libraries_that_have_no_row_too() {
        let (mut wizard, tx, rx) = asking();
        let server = [pair("media", "/srv/music"), pair("tunes", "/srv/music"), pair("talk", "/srv/talk")];
        wizard.apply(Done::Ping(Ok(Ok(server.to_vec()))));
        wizard.act(Act::RemoveAt(1));
        assert_eq!(rows(&wizard), [("media", "/srv/music", true)]);
        (wizard.username, wizard.password, wizard.confirm) = ("anna".into(), "hunter2".into(), "hunter2".into());
        wizard.act(Act::CreateAdmin);
        wizard.dispatch_queued(&tx);
        let logins: Vec<Vec<String>> = rx
            .try_iter()
            .filter_map(|(_, job)| match job {
                Job::Admin { vpaths, .. } => Some(vpaths),
                _ => None,
            })
            .collect();
        assert_eq!(logins, [["media", "tunes", "talk"]]);
    }

    /// A folder added before the answer that turns out to be one the server
    /// has: its row becomes the server's, under the server's name, and
    /// Continue sends nothing for it. A rename under way on it changes
    /// nothing, and the rest of the name still goes into its field: on the
    /// screen's keys a `q` would quit.
    #[test]
    fn a_folder_added_before_the_answer_that_the_server_has_becomes_its_row() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let (mut wizard, tx, rx) = asking();
        wizard.add_folder("/srv/music".to_string());
        wizard.act(Act::RenameFolder(0));
        wizard.apply(Done::Ping(Ok(Ok(vec![pair("tunes", "/srv/music")]))));
        assert_eq!(rows(&wizard), [("tunes", "/srv/music", true)]);
        type_keys(&mut wizard, &tx, "-queue");
        assert!(wizard.editing.as_ref().is_some_and(|(_, draft)| draft.value() == "media-queue"));
        type_keys(&mut wizard, &tx, "\r");
        assert!(wizard.editing.is_none());
        assert_eq!(rows(&wizard), [("tunes", "/srv/music", true)]);
        assert_eq!(wizard.note, Some((t!("note.committed_rename").to_string(), false)));
        wizard.act(Act::ContinueFolders);
        assert_eq!(sent(&mut wizard, &tx, &rx), [Vec::new()]);
    }

    /// The same folder under another spelling, with Continue pressed before
    /// the answer: the folders go up only once both rows are checked, so the
    /// new one is found out and is not sent. The server takes one folder
    /// under two names without a word, and would scan it twice. The row that
    /// goes is the new one, though the server's is checked last.
    #[test]
    fn another_spelling_of_a_servers_folder_is_found_before_anything_is_sent() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let (mut wizard, tx, rx) = asking();
        let checked = |path: &str| Done::Validated {
            path: path.to_string(),
            check: FolderCheck::Ok,
            canonical: Some("/srv/music".to_string()),
        };
        wizard.add_folder("/srv/music/".to_string());
        wizard.act(Act::ContinueFolders);
        wizard.dispatch_queued(&tx);
        wizard.apply(Done::Ping(Ok(Ok(vec![pair("media", "/srv/music")]))));
        wizard.dispatch_queued(&tx);
        wizard.apply(checked("/srv/music/"));
        wizard.dispatch_queued(&tx);
        assert!(batches(&rx).is_empty(), "the server's row is not checked yet");
        wizard.apply(checked("/srv/music"));
        assert_eq!(rows(&wizard), [("media", "/srv/music", true)]);
        assert_eq!(wizard.folders[0].check, FolderCheck::Ok);
        assert_eq!(wizard.folders[0].canonical.as_deref(), Some("/srv/music"));
        let (note, _) = wizard.note.clone().expect("the row that went is named");
        assert!(note.contains("/srv/music/") && note.contains("media"), "{note}");
        wizard.dispatch_queued(&tx);
        assert_eq!(batches(&rx), [Vec::new()], "nothing new for the server");
    }

    /// "removed ... — the same folder as ..." has the name that the folder
    /// which stays has from then on: alone in the list again it is `media`,
    /// and the words said `music`. They are for what was added here: two
    /// libraries that the server has of one folder have one row, and the
    /// second was said to be removed, though it stands on the server.
    #[test]
    fn removed_names_the_folder_that_stays_as_it_is_now_and_is_not_said_of_a_servers_library() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let checked = |path: &str| Done::Validated {
            path: path.to_string(),
            check: FolderCheck::Ok,
            canonical: Some("/srv/music".to_string()),
        };
        let (mut wizard, _tx, _rx) = asking();
        wizard.add_folder("/srv/music".to_string());
        wizard.add_folder("/srv/music/".to_string());
        assert_eq!(rows(&wizard), [("music", "/srv/music", false), ("music-2", "/srv/music/", false)]);
        wizard.apply(checked("/srv/music"));
        wizard.apply(checked("/srv/music/"));
        assert_eq!(rows(&wizard), [("media", "/srv/music", false)]);
        let removed = t!("note.removed_same", path = "/srv/music/", name = "media").to_string();
        assert_eq!(wizard.note, Some((removed, false)));

        for note in [None, Some(("what was said before".to_string(), true))] {
            let (mut wizard, _tx, _rx) = asking();
            wizard.apply(Done::Ping(Ok(Ok(vec![pair("media", "/srv/music"), pair("tunes", "/mnt/link")]))));
            wizard.note = note.clone();
            wizard.apply(checked("/srv/music"));
            wizard.apply(checked("/mnt/link"));
            assert_eq!(rows(&wizard), [("media", "/srv/music", true)]);
            assert_eq!(wizard.note, note, "the server has both, as before");
        }
    }

    /// A second spelling found while Continue waits, for the folders' checks
    /// alone or for a second ask for the server's list, went off the list
    /// under the busy words, and the next answer took away what was said of
    /// it. It is said on the next page.
    #[test]
    fn a_second_spelling_found_while_continue_waits_is_said_on_the_next_page() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let checked = |path: &str| Done::Validated {
            path: path.to_string(),
            check: FolderCheck::Ok,
            canonical: Some("/srv/music".to_string()),
        };
        let removed = t!("note.removed_same", path = "/srv/music/", name = "media").to_string();
        for unread in [false, true] {
            let (mut wizard, tx, rx) = asking();
            if unread {
                wizard.apply(Done::Ping(Ok(Err(ApiError::Config("no".into())))));
            }
            wizard.add_folder("/srv/music".to_string());
            wizard.add_folder("/srv/music/".to_string());
            wizard.act(Act::ContinueFolders);
            wizard.dispatch_queued(&tx);
            // The answers come in the order of the asks: the first call's
            // before the checks, a second one's after them.
            let mut answers = vec![checked("/srv/music"), checked("/srv/music/")];
            answers.insert(if unread { 2 } else { 0 }, Done::Ping(Ok(Ok(Vec::new()))));
            for answer in answers {
                wizard.apply(answer);
                wizard.dispatch_queued(&tx);
            }
            assert_eq!(batches(&rx), [[pair("media", "/srv/music")]]);
            wizard.apply(Done::FoldersCommitted { committed: vec![pair("media", "/srv/music")], error: None });
            let said = Some((removed.clone(), false));
            assert_eq!((wizard.screen, wizard.note.clone()), (Screen::Extras, said), "the list unread: {unread}");
        }
    }

    /// Of two spellings of one folder, the row that goes can be the one whose
    /// name is being typed. The name is typed on in the row that stays: the
    /// field went with its row, the rest of the word was the screen's keys,
    /// and the next `q` quit the wizard. So too where the row that stays is
    /// the server's, which takes no name: the field ends as it always does
    /// on such a row.
    #[test]
    fn a_name_being_typed_outlives_its_row_where_that_was_a_second_spelling() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let checked = |path: &str| Done::Validated {
            path: path.to_string(),
            check: FolderCheck::Ok,
            canonical: Some("/srv/music".to_string()),
        };
        let (mut wizard, tx, _rx) = asking();
        wizard.add_folder("/srv/music".to_string());
        wizard.add_folder("/srv/music/".to_string());
        wizard.act(Act::RenameFolder(1));
        type_keys(&mut wizard, &tx, "-");
        wizard.apply(checked("/srv/music"));
        wizard.apply(checked("/srv/music/"));
        assert_eq!(wizard.folders.len(), 1, "the second spelling went");
        assert_eq!(wizard.reveal, Some(0), "the row with the field is brought into view");
        type_keys(&mut wizard, &tx, "q\r");
        assert_eq!(rows(&wizard), [("music-2-q", "/srv/music", false)]);

        // The server's row stays, under the one that goes.
        let (mut wizard, tx, _rx) = asking();
        wizard.add_folder("/srv/music/".to_string());
        wizard.act(Act::RenameFolder(0));
        wizard.apply(Done::Ping(Ok(Ok(vec![pair("tunes", "/srv/music")]))));
        wizard.apply(checked("/srv/music/"));
        wizard.apply(checked("/srv/music"));
        assert_eq!(rows(&wizard), [("tunes", "/srv/music", true)]);
        type_keys(&mut wizard, &tx, "q\r");
        assert!(wizard.editing.is_none());
        assert_eq!(rows(&wizard), [("tunes", "/srv/music", true)]);
        assert_eq!(wizard.note, Some((t!("note.committed_rename").to_string(), false)));

        // The arrow keys' mark goes along with the name: left where it was,
        // it would lie on another folder, which `r` takes off the list.
        let (mut wizard, tx, _rx) = asking();
        wizard.add_folder("/srv/music/".to_string());
        wizard.add_folder("/srv/films".to_string());
        handle_key(&mut wizard, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        type_keys(&mut wizard, &tx, "\r-");
        wizard.apply(Done::Ping(Ok(Ok(vec![pair("tunes", "/srv/music")]))));
        wizard.apply(checked("/srv/music/"));
        wizard.apply(checked("/srv/music"));
        type_keys(&mut wizard, &tx, "\r");
        let paths = |wizard: &Wizard| wizard.folders.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        assert_eq!((paths(&wizard), wizard.sel), (vec!["/srv/films".to_string(), "/srv/music".to_string()], Some(1)));
        type_keys(&mut wizard, &tx, "r");
        assert_eq!(paths(&wizard), ["/srv/films"]);
    }

    /// A Continue pressed while the first answer is still out goes when it
    /// comes: the listing the path's typing asked for doesn't take its
    /// place, and its note stays up.
    #[test]
    fn a_continue_pressed_before_the_first_answer_is_not_lost_to_a_listing() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let (mut wizard, tx, rx) = asking();
        type_keys(&mut wizard, &tx, "t/srv/new\rc");
        assert!(wizard.pending_complete.is_some(), "the typing asked for a listing");
        assert!(sent(&mut wizard, &tx, &rx).is_empty(), "it waits for the answer");
        wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
        assert_eq!(wizard.busy.as_deref(), Some(&*t!("busy.committing_folders")));
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("media", "/srv/new")]]);
        wizard.apply(Done::FoldersCommitted { committed: vec![pair("media", "/srv/new")], error: None });
        assert!(wizard.screen == Screen::Extras && wizard.busy.is_none());
    }

    /// A path typed before the first call has even gone out (a window can
    /// have the keys before its first frame): its listing waits behind the
    /// call rather than go in its place.
    #[test]
    fn a_path_typed_before_the_first_call_goes_out_does_not_take_its_place() {
        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        wizard.queue(Op::Ping, "");
        wizard.act(Act::TypePath);
        for c in "/srv/".chars() {
            handle_key(&mut wizard, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert_eq!(wizard.queued, Some(Op::Ping));
        let (tx, _rx) = std::sync::mpsc::channel();
        wizard.dispatch_queued(&tx);
        wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
        assert_eq!(wizard.queued, Some(Op::Complete("/srv/".to_string())), "the listing is next");
    }

    /// The list touched after Continue was pressed, while that still waits:
    /// it is taken back, its note with it, and the list is sent when
    /// Continue is pressed again. Sent by itself, it left out the folder
    /// being typed, named a folder by the name being changed, or went on to
    /// the next screen with no folder at all.
    #[test]
    fn a_continue_that_waits_is_taken_back_when_the_list_is_touched() {
        for touch in [Act::TypePath, Act::RenameFolder(0), Act::RemoveAt(0)] {
            let (mut wizard, tx, rx) = asking();
            wizard.add_folder("/srv/new".to_string());
            wizard.act(Act::ContinueFolders);
            wizard.dispatch_queued(&tx);
            assert!(wizard.queued.is_some() && wizard.busy.is_some());
            wizard.act(touch.clone());
            assert!(wizard.queued.is_none() && wizard.busy.is_none(), "{touch:?}");
            wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
            assert!(sent(&mut wizard, &tx, &rx).is_empty(), "{touch:?}");
            assert_eq!(wizard.screen, Screen::Folders, "{touch:?}");
        }
        // The same behind the second ask for a list that was not read.
        for touch in [Act::TypePath, Act::RenameFolder(0), Act::RemoveAt(0)] {
            let (mut wizard, tx, rx) = asking();
            wizard.apply(Done::Ping(Ok(Err(ApiError::Config("no".into())))));
            wizard.add_folder("/srv/new".to_string());
            wizard.act(Act::ContinueFolders);
            wizard.dispatch_queued(&tx);
            assert!(wizard.sent == Some(Op::Ping) && wizard.busy.is_some());
            wizard.act(touch.clone());
            assert!(wizard.busy.is_none(), "{touch:?}");
            wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
            assert!(sent(&mut wizard, &tx, &rx).is_empty(), "{touch:?}");
        }
    }

    /// A first call that fails takes what waits behind it along: sent, it
    /// would fail too, and say so over why nothing here can work.
    #[test]
    fn a_first_call_that_fails_is_not_talked_over_by_the_continue_behind_it() {
        let (mut wizard, tx, rx) = asking();
        wizard.add_folder("/srv/new".to_string());
        wizard.act(Act::ContinueFolders);
        wizard.dispatch_queued(&tx);
        wizard.apply(Done::Ping(Err(ApiError::Unauthorized)));
        assert!(sent(&mut wizard, &tx, &rx).is_empty());
        assert!(wizard.busy.is_none() && wizard.note.as_ref().is_some_and(|(n, _)| n.contains("already set up")));
    }

    /// A server that answers but does not give the list of its folders is
    /// not one with none: that is said, and Continue asks once more before
    /// it sends. Read then, the list keeps a new folder off the server's
    /// names; not read, the folders go all the same, for the list may be
    /// refused for good, and Continue is never a dead end. A server that is
    /// gone by then ends it. Taken for none, the new folder went up as
    /// `media`, which the server had.
    #[test]
    fn a_list_that_was_not_read_is_said_and_continue_asks_once_more_then_sends() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let refused = || Done::Ping(Ok(Err(ApiError::Forbidden("no".into()))));
        let known = || Done::Ping(Ok(Ok(vec![pair("media", "/srv/music")])));
        let unread = t!("note.list_unread", button = t!("folders.continue_disabled")).to_string();
        // Continue pressed after the first answer, and before it.
        for late in [false, true] {
            for (second, name) in [(known(), "new"), (refused(), "media")] {
                let (mut wizard, tx, rx) = asking();
                wizard.add_folder("/srv/new".to_string());
                if late {
                    wizard.act(Act::ContinueFolders);
                    wizard.dispatch_queued(&tx);
                }
                wizard.apply(refused());
                assert_eq!(wizard.note, Some((unread.clone(), true)));
                if !late {
                    assert!(wizard.queued.is_none() && wizard.busy.is_none());
                    wizard.act(Act::ContinueFolders);
                }
                assert!(sent(&mut wizard, &tx, &rx).is_empty(), "the list first");
                assert_eq!(wizard.sent, Some(Op::Ping));
                wizard.apply(second);
                assert_eq!(wizard.busy.as_deref(), Some(&*t!("busy.committing_folders")));
                assert_eq!(sent(&mut wizard, &tx, &rx), [[pair(name, "/srv/new")]], "late: {late}");
                wizard.apply(Done::FoldersCommitted { committed: vec![pair(name, "/srv/new")], error: None });
                assert_eq!((wizard.screen, wizard.note.clone()), (Screen::Extras, None));
            }
        }

        // With no folder added it asks as well, as the words say: the
        // server's own are there to go on with then, a server with none
        // wants one first, and a list refused again is said again. Pressed
        // again as it is out, the one answer is for both.
        let empty = || Done::Ping(Ok(Ok(Vec::new())));
        let first = t!("note.need_folder").to_string();
        for twice in [false, true] {
            for (second, goes, note) in [(known(), true, None), (empty(), false, Some(&first)), (refused(), false, Some(&unread))] {
                let (mut wizard, tx, rx) = asking();
                wizard.apply(refused());
                for (face, live) in [("cells", cells_continue(&mut wizard)), ("the act", wizard.can_continue())] {
                    assert!(live, "{face}");
                }
                wizard.act(Act::ContinueFolders);
                assert!(sent(&mut wizard, &tx, &rx).is_empty());
                assert_eq!((&wizard.sent, wizard.busy.as_deref()), (&Some(Op::Ping), Some(&*t!("busy.reaching"))));
                if twice {
                    wizard.act(Act::ContinueFolders);
                }
                wizard.apply(second);
                let batches = sent(&mut wizard, &tx, &rx);
                assert!(batches.len() == usize::from(goes) && batches.iter().all(Vec::is_empty), "nothing of ours to send");
                if goes {
                    wizard.apply(Done::FoldersCommitted { committed: Vec::new(), error: None });
                }
                let screen = if goes { Screen::Extras } else { Screen::Folders };
                let note = note.map(|words| (words.clone(), true));
                assert_eq!((wizard.screen, wizard.busy.clone(), wizard.note.clone()), (screen, None, note), "pressed twice: {twice}");
            }
        }
        let (mut wizard, ..) = asking();
        wizard.apply(empty());
        assert!(!cells_continue(&mut wizard) && !wizard.can_continue(), "read, and no folder: dead");

        let (mut wizard, tx, rx) = asking();
        wizard.apply(refused());
        wizard.add_folder("/srv/new".to_string());
        wizard.act(Act::ContinueFolders);
        wizard.dispatch_queued(&tx);
        wizard.apply(Done::Ping(Err(ApiError::Network("refused".into()))));
        assert!(sent(&mut wizard, &tx, &rx).is_empty() && wizard.busy.is_none());
        assert!(wizard.said().is_some_and(|(note, _)| note.starts_with("could not reach the server")));
    }

    /// A first call that does not get through leaves the server's list
    /// unread as well: Continue is live with no folder added, and asks for
    /// the list before a folder goes. Taken for a server with no folders, it
    /// was sent the new one as `media`, a name it had, and refused it at
    /// every press. One that is set up already is asked for nothing more.
    #[test]
    fn a_first_call_that_does_not_get_through_leaves_the_servers_list_unread() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let (mut wizard, tx, rx) = asking();
        wizard.apply(Done::Ping(Err(ApiError::Network("refused".into()))));
        assert!(wizard.can_continue() && cells_continue(&mut wizard), "no folder added, and there is the list to ask for");
        wizard.add_folder("/srv/new".to_string());
        wizard.act(Act::ContinueFolders);
        assert!(sent(&mut wizard, &tx, &rx).is_empty(), "the list first");
        assert_eq!(wizard.sent, Some(Op::Ping));
        wizard.apply(Done::Ping(Ok(Ok(vec![pair("media", "/srv/music")]))));
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("new", "/srv/new")]], "under a name the server has not");

        let (mut wizard, ..) = asking();
        wizard.apply(Done::Ping(Err(ApiError::Unauthorized)));
        assert!(!wizard.can_continue() && !cells_continue(&mut wizard), "set up already: nothing to ask for");
    }

    /// The list touched while the folders are on their way: the answer is
    /// about the folders that were sent, under the names they were sent by,
    /// whichever rows they are in by then. A folder added meanwhile holds
    /// the wizard on this screen until it is sent as well, and so does one
    /// about to be: the picker asked for, a path or a name being typed.
    #[test]
    fn the_answer_to_continue_is_for_the_folders_sent_not_for_their_rows() {
        let (mut wizard, tx, rx) = asking();
        wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
        wizard.add_folder("/srv/a".to_string());
        wizard.act(Act::ContinueFolders);
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("media", "/srv/a")]]);
        // Another folder: alone no more, the first would have a new name.
        wizard.add_folder("/srv/b".to_string());
        wizard.act(Act::RenameFolder(0));
        wizard.apply(Done::FoldersCommitted { committed: vec![pair("media", "/srv/a")], error: None });
        type_keys(&mut wizard, &tx, "x\r");
        assert_eq!(rows(&wizard), [("media", "/srv/a", true), ("b", "/srv/b", false)]);
        assert_eq!(wizard.screen, Screen::Folders, "there is a folder to send yet");
        // Two sent, the first row removed, the second folder refused.
        wizard.add_folder("/srv/c".to_string());
        wizard.act(Act::ContinueFolders);
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("b", "/srv/b"), pair("c", "/srv/c")]]);
        wizard.act(Act::RemoveAt(1));
        let refused = Some(("c".to_string(), ApiError::Config("no".into())));
        wizard.apply(Done::FoldersCommitted { committed: vec![pair("b", "/srv/b")], error: refused });
        assert_eq!(
            rows(&wizard),
            [("media", "/srv/a", true), ("c", "/srv/c", false), ("b", "/srv/b", true)],
            "the refused one is still to send, and the one the server took is in the list",
        );
        for next in [Act::TypePath, Act::BrowseNative, Act::RenameFolder(1)] {
            let (mut wizard, tx, rx) = asking();
            wizard.apply(Done::Ping(Ok(Ok(vec![pair("media", "/srv/a")]))));
            wizard.add_folder("/srv/c".to_string());
            wizard.act(Act::ContinueFolders);
            assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("c", "/srv/c")]]);
            wizard.act(next.clone());
            wizard.apply(Done::FoldersCommitted { committed: vec![pair("c", "/srv/c")], error: None });
            assert_eq!(wizard.screen, Screen::Folders, "{next:?}");
            (wizard.modal, wizard.queued, wizard.editing) = (Modal::None, None, None);
            wizard.act(Act::ContinueFolders);
            assert_eq!(sent(&mut wizard, &tx, &rx), [Vec::new()]);
            wizard.apply(Done::FoldersCommitted { committed: Vec::new(), error: None });
            assert_eq!(wizard.screen, Screen::Extras, "{next:?}: nothing more to send");
        }
    }

    /// A folder whose answer is lost can be on the server all the same. After
    /// a failure Continue reads the server's list before it sends: the folder
    /// is the server's row then, and the ones behind it go. Sent again, it
    /// was refused for its name at every press, and they never went.
    #[test]
    fn a_folder_whose_answer_was_lost_does_not_hold_back_those_behind_it() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let (mut wizard, tx, rx) = asking();
        wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
        wizard.add_folder("/srv/music".to_string());
        wizard.add_folder("/srv/x".to_string());
        wizard.act(Act::ContinueFolders);
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("music", "/srv/music"), pair("x", "/srv/x")]]);
        let error = Some(("music".to_string(), ApiError::Network("timed out".into())));
        wizard.apply(Done::FoldersCommitted { committed: Vec::new(), error });
        assert!(wizard.screen == Screen::Folders && wizard.note.as_ref().is_some_and(|(_, gold)| *gold), "a failure");
        wizard.act(Act::ContinueFolders);
        assert!(sent(&mut wizard, &tx, &rx).is_empty(), "the server's list first");
        assert_eq!(wizard.sent, Some(Op::Ping));
        wizard.apply(Done::Ping(Ok(Ok(vec![pair("music", "/srv/music")]))));
        assert_eq!(rows(&wizard), [("music", "/srv/music", true), ("x", "/srv/x", false)]);
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("x", "/srv/x")]], "the one behind it, alone");
        wizard.apply(Done::FoldersCommitted { committed: vec![pair("x", "/srv/x")], error: None });
        assert_eq!((wizard.screen, wizard.note.clone()), (Screen::Extras, None));
    }

    /// A folder renamed, or taken off the list, while it was on its way is
    /// on the server as it was sent, and that is said, by name, for the
    /// screen goes on without its row: the wizard put back what it had been
    /// told without a word. The one taken off is said first. A name that
    /// changed with the list alone (`media` once there is a second folder)
    /// was nobody's wish, and going back to it is not news.
    #[test]
    fn what_was_changed_on_its_way_to_the_server_is_said_not_to_hold() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let both = || Done::FoldersCommitted { committed: vec![pair("a", "/srv/a"), pair("b", "/srv/b")], error: None };
        let renamed = (t!("note.committed_renamed", name = "a").to_string(), false);
        let removed = (t!("note.committed_remove", name = "b").to_string(), false);
        for (remove, said) in [(false, renamed), (true, removed)] {
            let (mut wizard, tx, rx) = asking();
            wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
            wizard.add_folder("/srv/a".to_string());
            wizard.add_folder("/srv/b".to_string());
            wizard.act(Act::ContinueFolders);
            assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("a", "/srv/a"), pair("b", "/srv/b")]]);
            wizard.act(Act::RenameFolder(0));
            type_keys(&mut wizard, &tx, "x\r");
            if remove {
                wizard.act(Act::RemoveAt(1));
            }
            wizard.apply(both());
            assert_eq!(rows(&wizard), [("a", "/srv/a", true), ("b", "/srv/b", true)], "as they were sent");
            assert_eq!((wizard.screen, wizard.note.clone()), (Screen::Extras, Some(said)));
        }

        // Continue pressed again after the change, its busy line over the
        // words by the time they come, and the change followed by another
        // folder's failure: they are said once the folders have gone through.
        for fails in [false, true] {
            let (mut wizard, tx, rx) = asking();
            wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
            wizard.add_folder("/srv/a".to_string());
            wizard.add_folder("/srv/b".to_string());
            wizard.act(Act::ContinueFolders);
            assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("a", "/srv/a"), pair("b", "/srv/b")]]);
            wizard.act(Act::RenameFolder(0));
            type_keys(&mut wizard, &tx, "x\r");
            if fails {
                let error = Some(("b".to_string(), ApiError::Network("refused".into())));
                wizard.apply(Done::FoldersCommitted { committed: vec![pair("a", "/srv/a")], error });
                assert!(wizard.note.as_ref().is_some_and(|(_, gold)| *gold), "the failure first");
            }
            wizard.act(Act::ContinueFolders);
            if fails {
                assert!(sent(&mut wizard, &tx, &rx).is_empty() && wizard.sent == Some(Op::Ping), "the server's list first");
                wizard.apply(Done::Ping(Ok(Ok(vec![pair("a", "/srv/a")]))));
            } else {
                wizard.apply(both());
                assert!(wizard.screen == Screen::Folders && wizard.busy.is_some(), "the second Continue has the line");
            }
            let rest = if fails { vec![pair("b", "/srv/b")] } else { Vec::new() };
            assert_eq!(sent(&mut wizard, &tx, &rx), std::slice::from_ref(&rest));
            wizard.apply(Done::FoldersCommitted { committed: rest, error: None });
            let said = (t!("note.committed_renamed", name = "a").to_string(), false);
            assert_eq!((wizard.screen, wizard.note.clone()), (Screen::Extras, Some(said)), "fails: {fails}");
            assert!(wizard.unsaid.is_none(), "and once");
        }

        let (mut wizard, tx, rx) = asking();
        wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
        wizard.add_folder("/srv/a".to_string());
        wizard.act(Act::ContinueFolders);
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("media", "/srv/a")]]);
        wizard.add_folder("/srv/b".to_string());
        assert_eq!(wizard.folders[0].name, "a", "not alone any more");
        wizard.apply(Done::FoldersCommitted { committed: vec![pair("media", "/srv/a")], error: None });
        assert_eq!(wizard.note, None);
    }

    /// A name being typed as the server takes its folder, or turns out to
    /// have it, goes nowhere. Ended by Continue, the line that says so was
    /// under the busy words in the same moment, and gone with the next
    /// answer: it is said by the folder's name as the folders have gone
    /// through. So too with a name that was given already as the server's
    /// first answer came, with Continue waiting for it: that one went without
    /// a word. A name left as it was, or typed as the server has it, is no
    /// loss.
    #[test]
    fn a_name_typed_for_a_folder_the_server_has_is_said_to_be_lost() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let stays = |name: &str| Some((t!("note.committed_renamed", name = name).to_string(), false));
        let (mut wizard, tx, rx) = asking();
        wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
        wizard.add_folder("/srv/a".to_string());
        wizard.add_folder("/srv/b".to_string());
        wizard.act(Act::ContinueFolders);
        let went = vec![pair("a", "/srv/a"), pair("b", "/srv/b")];
        assert_eq!(sent(&mut wizard, &tx, &rx), std::slice::from_ref(&went));
        wizard.act(Act::RenameFolder(1));
        type_keys(&mut wizard, &tx, "x");
        wizard.apply(Done::FoldersCommitted { committed: went, error: None });
        assert!(wizard.screen == Screen::Folders && wizard.editing.is_some(), "the name is still being typed");
        wizard.act(Act::ContinueFolders);
        assert_eq!(sent(&mut wizard, &tx, &rx), [Vec::new()], "nothing new for the server");
        wizard.apply(Done::FoldersCommitted { committed: Vec::new(), error: None });
        assert_eq!((wizard.screen, wizard.note.clone()), (Screen::Extras, stays("b")));

        // The same with the server's first answer, which has the folder: it
        // comes over the field, or finds Continue pressed already.
        let cases = [("-2", "tunes", stays("tunes")), ("", "tunes", None), ("-2", "media-2", None)];
        for waits in [false, true] {
            for (typed, servers, said) in cases.clone() {
                let (mut wizard, tx, rx) = asking();
                wizard.add_folder("/srv/music".to_string());
                wizard.act(Act::RenameFolder(0));
                type_keys(&mut wizard, &tx, typed);
                let answer = Done::Ping(Ok(Ok(vec![pair(servers, "/srv/music")])));
                if waits {
                    wizard.act(Act::ContinueFolders);
                    wizard.apply(answer);
                } else {
                    wizard.apply(answer);
                    wizard.act(Act::ContinueFolders);
                }
                assert_eq!(sent(&mut wizard, &tx, &rx), [Vec::new()], "nothing new for the server");
                wizard.apply(Done::FoldersCommitted { committed: Vec::new(), error: None });
                let when = format!("Continue waits: {waits}, {typed:?} typed on, the server's: {servers}");
                assert_eq!((wizard.screen, wizard.note.clone()), (Screen::Extras, said), "{when}");
            }
        }
    }

    /// Whether the cells draw the first page's Continue as a button to press.
    fn cells_continue(wizard: &mut Wizard) -> bool {
        draw_100x30(wizard);
        wizard.ui.clicks.iter().any(|(_, act)| *act == Act::ContinueFolders)
    }

    /// A folder added and one removed before the next frame: the row the
    /// list was to scroll to has moved, or is gone, and the draw asks for no
    /// row past the end.
    #[test]
    fn the_row_to_scroll_to_follows_a_removal() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        for (remove, reveal) in [(0, Some(0)), (1, None)] {
            let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
            wizard.add_folder("/srv/a".to_string());
            wizard.add_folder("/srv/b".to_string());
            wizard.act(Act::RemoveAt(remove));
            assert_eq!(wizard.reveal, reveal);
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).expect("terminal");
            terminal.draw(|frame| cells::render(frame, &mut wizard)).expect("a frame");
        }
    }

    /// A folder's listing that comes once the browser was closed, by Esc, by
    /// its close or its add, or left for a path typed, opens nothing, and a
    /// refusal says nothing: on a slow disk the browser came up again under
    /// the hand. So too where the first listing is called off before the
    /// browser is up. One that is waited for is shown.
    #[test]
    fn a_listing_nobody_waits_for_any_more_opens_nothing_and_says_nothing() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let listing = |path: &str| {
            let dirs = vec![crate::api::types::DirEntry { name: "Music".to_string() }];
            crate::api::types::DirListing { path: path.to_string(), directories: dirs, files: Vec::new() }
        };
        let esc = |w: &mut Wizard| {
            handle_key(w, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        };
        type Close<'a> = &'a dyn Fn(&mut Wizard);
        let act = |act: Act| move |w: &mut Wizard| assert!(w.act(act.clone()).is_none());
        let (cancel, add, typed) = (act(Act::BrowseCancel), act(Act::BrowseAdd), act(Act::TypePath));
        let closes: [(&str, Close); 4] =
            [("Esc", &esc), ("close", &cancel), ("add", &add), ("a path typed", &typed)];
        for (how, close) in closes {
            for late in [Ok(listing("/home/anna/Music")), Err("EIO".to_string())] {
                let (mut wizard, tx, _rx) = asking();
                wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
                wizard.browse(Op::OpenBrowser("/home/anna".to_string()));
                wizard.dispatch_queued(&tx);
                wizard.apply(Done::Browsed(Ok(listing("/home/anna"))));
                assert!(matches!(&wizard.modal, Modal::Browser(b) if b.path == "/home/anna"), "waited for: shown");
                wizard.act(Act::BrowseEnter);
                wizard.dispatch_queued(&tx);
                close(&mut wizard);
                let (modal, note) = (wizard.modal.clone(), wizard.note.clone());
                assert!(!matches!(modal, Modal::Browser(_)), "{how}");
                wizard.apply(Done::Browsed(late));
                assert_eq!((&wizard.modal, &wizard.note), (&modal, &note), "{how}");
            }
        }

        // Called off before it was up: no words about it stay behind.
        for (how, close) in [("Esc", &esc as Close), ("a path typed", &typed)] {
            let (mut wizard, tx, _rx) = asking();
            wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
            wizard.act(Act::BrowseNative);
            wizard.dispatch_queued(&tx);
            wizard.apply(Done::Picked(picker::Pick::Unavailable("no session bus".into())));
            wizard.dispatch_queued(&tx);
            assert!(matches!(wizard.sent, Some(Op::OpenBrowser(_))));
            close(&mut wizard);
            wizard.apply(Done::Browsed(Ok(listing("/home/anna"))));
            wizard.open_browser();
            assert!(!matches!(wizard.modal, Modal::Browser(_)), "{how}");
            assert_eq!(wizard.note, None, "{how}: said of a browser that does not open");
        }
    }

    /// The browser that stands in for a folder dialog comes when it can, and
    /// never over what is being done: a name being typed keeps its keys (an
    /// `a` among them was the browser's own, and added the folder it showed),
    /// and the language list stays. It opens as they are done with, and says
    /// why it is there. A Continue pressed meanwhile goes on to the next page
    /// without it.
    #[test]
    fn the_folder_browser_waits_for_a_name_being_typed_and_for_another_window() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let press = |w: &mut Wizard, code: KeyCode| {
            assert!(handle_key(w, KeyEvent::new(code, KeyModifiers::NONE)).is_none());
        };
        // One frame, with an answer of the worker's come before it.
        let frame = |w: &mut Wizard, wires: &Wires, done: Option<Done>| {
            if let Some(done) = done {
                wires.done.send(done).expect("the frame half listens");
            }
            let _ = frame_once(w, wires, &mut Vec::new());
        };
        let none = || Some(Done::Picked(picker::Pick::Unavailable("no session bus".into())));
        let listing = || {
            let dirs = vec![crate::api::types::DirEntry { name: "Music".to_string() }];
            let listing = crate::api::types::DirListing { path: "/home/anna".to_string(), directories: dirs, files: Vec::new() };
            Some(Done::Browsed(Ok(listing)))
        };
        let why = Some((t!("note.no_picker", why = "no session bus").to_string(), false));
        let up = |w: &Wizard| matches!(&w.modal, Modal::Browser(b) if b.path == "/home/anna");
        // `early`: what is done here comes before the word that there is no
        // dialog, else after it, the first listing still out.
        for early in [true, false] {
            let picked = |busy: Act| {
                let wires = wires();
                let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
                wizard.queue(Op::Ping, "");
                wizard.dispatch_queued(&wires.to_worker);
                frame(&mut wizard, &wires, Some(Done::Ping(Ok(Ok(Vec::new())))));
                wizard.add_folder("/srv/new".to_string());
                wizard.act(Act::BrowseNative);
                frame(&mut wizard, &wires, None);
                assert_eq!(wizard.sent, Some(Op::PickNative));
                if early {
                    wizard.act(busy.clone());
                }
                frame(&mut wizard, &wires, none());
                if !early {
                    assert!(matches!(wizard.sent, Some(Op::OpenBrowser(_))));
                    wizard.act(busy);
                }
                (wizard, wires)
            };

            for (end, name) in [(KeyCode::Enter, "mediaaa"), (KeyCode::Esc, "media")] {
                let (mut wizard, wires) = picked(Act::RenameFolder(0));
                press(&mut wizard, KeyCode::Char('a'));
                frame(&mut wizard, &wires, listing());
                press(&mut wizard, KeyCode::Char('a'));
                frame(&mut wizard, &wires, None);
                assert!(wizard.editing.is_some() && wizard.modal == Modal::None, "early: {early}: typed on");
                assert_eq!((wizard.folders.len(), wizard.note.clone()), (1, None), "early: {early}");
                press(&mut wizard, end);
                assert_eq!(wizard.folders[0].name, name, "early: {early}: every letter was the name's");
                frame(&mut wizard, &wires, None);
                assert!(up(&wizard) && wizard.note == why, "early: {early}: then it opens");
            }

            let (mut wizard, wires) = picked(Act::OpenLanguage);
            frame(&mut wizard, &wires, listing());
            assert!(wizard.modal == Modal::Language(0) && wizard.note.is_none(), "early: {early}: the list stays");
            press(&mut wizard, KeyCode::Esc);
            frame(&mut wizard, &wires, None);
            assert!(up(&wizard) && wizard.note == why, "early: {early}: then it opens");

            // Continue asks for no browser: neither one still to be listed
            // nor one that waits behind the name opens on the way on.
            for named in [false, true] {
                let (mut wizard, wires) = picked(if named { Act::RenameFolder(0) } else { Act::ContinueFolders });
                if named || !early {
                    frame(&mut wizard, &wires, listing());
                }
                if named {
                    wizard.act(Act::ContinueFolders);
                }
                let said = format!("early: {early}, a name being typed: {named}");
                assert_eq!(sent(&mut wizard, &wires.to_worker, &wires.jobs), [[pair("media", "/srv/new")]], "{said}");
                let committed = Done::FoldersCommitted { committed: vec![pair("media", "/srv/new")], error: None };
                frame(&mut wizard, &wires, Some(committed));
                assert_eq!((wizard.screen, &wizard.modal), (Screen::Extras, &Modal::None), "{said}");
            }
        }
    }

    /// No folder dialog on this system, said late: the wizard's own browser
    /// opens in its place where nothing else was asked for since. A Continue
    /// that waits goes up, where the browser's listing took its place, and a
    /// path being typed is left alone, neither with words about a browser
    /// that does not open.
    #[test]
    fn no_folder_dialog_opens_the_browser_only_where_nothing_else_is_wanted() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let none = || Done::Picked(picker::Pick::Unavailable("no session bus".into()));
        let picking = || {
            let (mut wizard, tx, rx) = asking();
            wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
            wizard.add_folder("/srv/new".to_string());
            wizard.act(Act::BrowseNative);
            wizard.dispatch_queued(&tx);
            assert_eq!(wizard.sent, Some(Op::PickNative));
            (wizard, tx, rx)
        };
        let (mut wizard, _tx, _rx) = picking();
        wizard.apply(none());
        assert!(matches!(wizard.queued, Some(Op::OpenBrowser(_))) && wizard.browsing);
        assert_eq!(wizard.note, None, "said as the browser opens");

        // Pressed again behind Continue, the add card asks for no second
        // dialog, and Continue still waits.
        for again in [false, true] {
            let (mut wizard, tx, rx) = picking();
            wizard.act(Act::ContinueFolders);
            if again {
                wizard.act(Act::BrowseNative);
            }
            wizard.dispatch_queued(&tx);
            wizard.apply(none());
            assert_eq!((wizard.queued.clone(), wizard.note.clone()), (Some(Op::CommitFolders), None));
            assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("media", "/srv/new")]], "Continue goes");
        }

        let (mut wizard, _tx, _rx) = picking();
        wizard.act(Act::TypePath);
        wizard.apply(none());
        assert!(matches!(wizard.modal, Modal::PathEntry(_)) && wizard.queued.is_none() && wizard.note.is_none());

        let browser = Modal::Browser(Browse { path: "/srv/music".to_string(), dirs: Vec::new(), sel: 0 });
        for up in [Modal::PathEntry(PathDraft::default()), browser] {
            let (mut wizard, _tx, _rx) = picking();
            wizard.modal = up.clone();
            wizard.apply(none());
            assert!(wizard.modal == up && wizard.queued.is_none(), "one that is up stays where it is");
        }
    }

    /// A folder dialog called off before the word that this system has none:
    /// no browser opens in its place, and nothing is said of one. It opened
    /// after Esc, and after a path had been typed and entered instead. Esc
    /// takes back an ask that still waits behind the first call as well.
    /// Asked for again it is wanted again, though the first ask is still out.
    #[test]
    fn a_folder_dialog_called_off_brings_no_browser_in_its_place() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let (mut wizard, tx, rx) = asking();
        type_keys(&mut wizard, &tx, "b");
        assert_eq!(wizard.queued, Some(Op::PickNative), "behind the first call");
        type_keys(&mut wizard, &tx, "\x1b");
        assert!(wizard.queued.is_none() && wizard.busy.is_none(), "taken back, its busy line with it");
        wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
        wizard.dispatch_queued(&tx);
        assert_eq!(picks(&rx), 0, "no dialog comes after Esc");

        for (keys, opens) in [("\x1b", false), ("t/srv/new\r", false), ("\x1bb", true)] {
            let (mut wizard, tx, rx) = asking();
            wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
            type_keys(&mut wizard, &tx, "b");
            assert_eq!(wizard.sent, Some(Op::PickNative));
            type_keys(&mut wizard, &tx, keys);
            wizard.apply(Done::Picked(picker::Pick::Unavailable("no session bus".into())));
            let asked = matches!(wizard.queued, Some(Op::OpenBrowser(_)));
            assert_eq!((asked, &wizard.modal, &wizard.note), (opens, &Modal::None, &None), "{keys:?}");
            assert_eq!(picks(&rx), 1, "{keys:?}: one ask for a dialog");
        }
    }

    /// The add card pressed twice opens one folder dialog: the second press
    /// waited behind the first, and its dialog came up as the first was put
    /// away. Once that is answered, a press opens it again.
    #[test]
    fn two_presses_of_the_add_card_open_one_dialog() {
        let (mut wizard, tx, rx) = asking();
        wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
        for _ in 0..2 {
            wizard.act(Act::BrowseNative);
            wizard.dispatch_queued(&tx);
        }
        wizard.apply(Done::Picked(picker::Pick::Cancelled));
        wizard.dispatch_queued(&tx);
        assert_eq!(picks(&rx), 1);
        wizard.act(Act::BrowseNative);
        wizard.dispatch_queued(&tx);
        assert_eq!(picks(&rx), 1, "and again once it is answered");
    }

    /// A folder's check comes beside the call that is out, not as its
    /// answer: the call is still out after it, and a second Continue waits.
    #[test]
    fn a_folders_check_does_not_end_the_call_that_is_out() {
        let (mut wizard, tx, rx) = asking();
        wizard.add_folder("/srv/new".to_string());
        wizard.dispatch_queued(&tx);
        wizard.act(Act::ContinueFolders);
        wizard.apply(Done::Validated { path: "/srv/new".to_string(), check: FolderCheck::Ok, canonical: None });
        assert!(wizard.sent == Some(Op::Ping) && wizard.busy.is_some(), "the first answer is still to come");
        wizard.dispatch_queued(&tx);
        assert!(batches(&rx).is_empty());
    }

    /// A wizard whose first call is out, with its worker's end.
    #[allow(clippy::type_complexity)]
    fn asking() -> (Wizard, Sender<(Arc<Client>, Job)>, Receiver<(Arc<Client>, Job)>) {
        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        let (tx, rx) = std::sync::mpsc::channel();
        wizard.queue(Op::Ping, "");
        wizard.dispatch_queued(&tx);
        (wizard, tx, rx)
    }

    fn pair(name: &str, path: &str) -> (String, String) {
        (name.to_string(), path.to_string())
    }

    /// The rows: name, path, whether the server has it.
    fn rows(wizard: &Wizard) -> Vec<(&str, &str, bool)> {
        wizard.folders.iter().map(|f| (f.name.as_str(), f.path.as_str(), f.committed)).collect()
    }

    /// Types `keys`, a frame's dispatch after each. None of them ends the
    /// wizard.
    fn type_keys(wizard: &mut Wizard, to_worker: &Sender<(Arc<Client>, Job)>, keys: &str) {
        for c in keys.chars() {
            let code = match c {
                '\r' => KeyCode::Enter,
                '\x1b' => KeyCode::Esc,
                c => KeyCode::Char(c),
            };
            assert!(handle_key(wizard, KeyEvent::new(code, KeyModifiers::NONE)).is_none(), "{c:?} quit the wizard");
            wizard.dispatch_queued(to_worker);
        }
    }

    /// How many folder dialogs were asked for since the last look.
    fn picks(jobs: &Receiver<(Arc<Client>, Job)>) -> usize {
        jobs.try_iter().filter(|(_, job)| matches!(job, Job::Plain(Op::PickNative))).count()
    }

    /// The folder batches sent since the last look, in order.
    fn batches(jobs: &Receiver<(Arc<Client>, Job)>) -> Vec<Vec<(String, String)>> {
        let folders = |(_, job)| match job {
            Job::Folders(batch) => Some(batch),
            _ => None,
        };
        jobs.try_iter().filter_map(folders).collect()
    }

    /// [`batches`] after a dispatch, with every folder's check answered as
    /// a path this machine has nothing to say about, and one more.
    fn sent(
        wizard: &mut Wizard,
        to_worker: &Sender<(Arc<Client>, Job)>,
        jobs: &Receiver<(Arc<Client>, Job)>,
    ) -> Vec<Vec<(String, String)>> {
        wizard.dispatch_queued(to_worker);
        let mut sent = Vec::new();
        for (_, job) in jobs.try_iter() {
            match job {
                Job::Plain(Op::Validate(path)) => {
                    wizard.apply(Done::Validated { path, check: FolderCheck::Ok, canonical: None });
                }
                Job::Folders(batch) => sent.push(batch),
                _ => {}
            }
        }
        wizard.dispatch_queued(to_worker);
        sent.extend(batches(jobs));
        sent
    }

    #[test]
    fn user_typed_names_survive_resync_and_join_dedup() {
        let mut folders = vec![folder("/a/Music"), folder("/b/Music")];
        sync_names(&mut folders, &[]);
        assert_eq!(folders[1].name, "music-2", "same basename dedups");
        folders[0].name = "vinyl".to_string();
        folders[0].named_by_user = true;
        folders.push(folder("/c/Vinyl"));
        sync_names(&mut folders, &[]);
        assert_eq!(folders[0].name, "vinyl", "the typed name is never touched");
        assert_eq!(folders[2].name, "vinyl-2", "and it counts as taken");
    }

    #[test]
    fn names_are_sanitized_to_the_server_charset() {
        assert_eq!(sanitize_name("My Music! (2024)"), "my-music-2024");
        assert_eq!(sanitize_name("---"), "");
        assert_eq!(derive_name("/srv/Ünicode Beats/"), "nicode-beats");
        assert_eq!(derive_name("C:\\Users\\anna\\My Music"), "my-music");
        assert_eq!(derive_name("///"), "folder");
    }

    #[test]
    fn server_paths_join_and_climb_in_their_own_separator_family() {
        assert_eq!(join_server_path("/home/anna", "Music"), "/home/anna/Music");
        assert_eq!(join_server_path("C:\\Users", "anna"), "C:\\Users\\anna");
        assert_eq!(parent_server_path("/home/anna/Music").as_deref(), Some("/home/anna"));
        assert_eq!(parent_server_path("/home").as_deref(), Some("/"));
        assert_eq!(parent_server_path("/"), None);
        assert_eq!(parent_server_path("C:\\Users\\anna").as_deref(), Some("C:\\Users"));
        assert_eq!(parent_server_path("C:\\Users").as_deref(), Some("C:"));
    }

    #[test]
    fn path_input_splits_into_listable_dir_and_partial() {
        assert_eq!(split_input(""), ("~".to_string(), String::new()));
        assert_eq!(split_input("Mus"), ("~".to_string(), "Mus".to_string()));
        assert_eq!(split_input("/"), ("/".to_string(), String::new()));
        assert_eq!(split_input("/Users/an"), ("/Users/".to_string(), "an".to_string()));
        assert_eq!(split_input("C:\\Us"), ("C:\\".to_string(), "Us".to_string()));
    }

    /// The list is read where it lies (performance audit #115): its length
    /// and the rows a frame shows come borrowed, whatever the listing's
    /// size, and only an accepted suggestion is copied.
    #[test]
    fn suggestions_are_counted_and_windowed_where_they_lie() {
        let entries: Vec<String> = (0..5000).map(|i| format!("Artist {i:04}")).collect();
        let mut draft = PathDraft { text: "/srv/music/".into(), entries, ..PathDraft::default() };
        assert_eq!(draft.suggestion_count(), 5000, "an empty partial matches every folder");
        assert_eq!(draft.suggestions().skip(4998).take(6).collect::<Vec<_>>(), vec!["Artist 4998", "Artist 4999"]);
        draft.text = "/srv/music/artist 12".into();
        assert_eq!(draft.suggestion_count(), 100);
        assert_eq!(draft.suggestion(0), Some("Artist 1200"));
        assert_eq!(draft.suggestion(99), Some("Artist 1299"));
        assert_eq!(draft.suggestion(100), None);
    }

    #[test]
    fn suggestions_filter_case_insensitively_and_share_a_prefix() {
        assert!(starts_with_fold("Music", "mus"));
        assert!(!starts_with_fold("Music", "musik"));
        let items = vec!["Music".to_string(), "Musicals".to_string(), "music-old".to_string()];
        assert_eq!(common_prefix(&items), "Music");
        assert_eq!(common_prefix(&["Music", "musicals"]), "Music", "borrowed names alike");
        assert_eq!(common_prefix::<&str>(&[]), "");
    }

    #[test]
    fn accepting_a_suggestion_extends_into_the_resolved_dir() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.modal = Modal::PathEntry(PathDraft {
            text: "Mus".into(),
            listed_for: "~".to_string(),
            listed_path: "/home/anna".to_string(),
            entries: vec!["Music".to_string(), "Movies".to_string()],
            ..PathDraft::default()
        });
        wizard.accept_suggestion(0);
        let Modal::PathEntry(draft) = &wizard.modal else { panic!("modal closed") };
        assert_eq!(draft.text.value(), "/home/anna/Music/");
        assert!(
            matches!(&wizard.queued, Some(Op::Complete(dir)) if dir == "/home/anna/Music/"),
            "stepping into the dir must queue its listing"
        );
    }

    #[test]
    fn is_under_respects_separator_boundaries() {
        assert!(is_under("/a/b", "/a"));
        assert!(is_under("/a/b/c", "/a"));
        assert!(!is_under("/ab", "/a"), "prefix without a boundary is not nesting");
        assert!(!is_under("/a", "/a"), "equal is duplicate, not nested");
        assert!(!is_under("/a", "/a/b"), "a parent is not under its child");
        assert!(is_under(r"C:\\music\\rock", r"C:\\music"));
    }

    #[test]
    fn validation_marks_problems_and_removes_other_spellings_of_the_same_folder() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.add_folder("/media/music".to_string());
        wizard.add_folder("/media/music/rock".to_string());
        wizard.add_folder("/media/music-link".to_string());
        assert_eq!(wizard.pending_validate.len(), 3, "every add queues a validation");

        // The parent and child land: the child gets the nested mark.
        wizard.apply(Done::Validated {
            path: "/media/music".to_string(),
            check: FolderCheck::Ok,
            canonical: Some("/media/music".to_string()),
        });
        wizard.apply(Done::Validated {
            path: "/media/music/rock".to_string(),
            check: FolderCheck::Ok,
            canonical: Some("/media/music/rock".to_string()),
        });
        assert_eq!(wizard.folders[1].nested_in.as_deref(), Some("/media/music"));
        assert!(wizard.said().is_some_and(|(n, _)| n.contains("scanned twice")));

        // A symlink spelling of the parent lands: removed, with the why.
        wizard.apply(Done::Validated {
            path: "/media/music-link".to_string(),
            check: FolderCheck::Ok,
            canonical: Some("/media/music".to_string()),
        });
        assert_eq!(wizard.folders.len(), 2, "the duplicate spelling is dropped");
        assert!(wizard.note.as_ref().is_some_and(|(n, _)| n.contains("the same folder as")));

        // Removing the parent clears the child's nested mark.
        wizard.remove_at(0);
        assert!(wizard.folders[0].nested_in.is_none());

        // A missing path is marked and said, but never blocks the list.
        wizard.add_folder("/definitely/not/real".to_string());
        wizard.apply(Done::Validated {
            path: "/definitely/not/real".to_string(),
            check: FolderCheck::Missing,
            canonical: None,
        });
        let bad = wizard.folders.iter().find(|f| f.path == "/definitely/not/real").unwrap();
        assert_eq!(bad.check, FolderCheck::Missing);
        assert!(wizard.said().is_some_and(|(n, err)| err && n.contains("not found")));
    }

    /// A folder's check lands beside the call that is out, before or after
    /// it. What it found is said under a failed call's note, not over it,
    /// and only while the folder is in the list, by the name it has there:
    /// it stood on after its folder was removed. It is Folders' own: the
    /// next page has other things to say, and it is not there again on the
    /// way back from a server that took the folder.
    #[test]
    fn a_folders_warning_stands_under_a_failed_calls_note_and_goes_with_its_folder() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let missing = || Done::Validated { path: "/srv/gone".to_string(), check: FolderCheck::Missing, canonical: None };
        // The page's own line for it, on the row over the keys.
        let line = |wizard: &mut Wizard| row_text(&draw_100x30(wizard), 24).trim().to_string();
        let (mut wizard, tx, _rx) = asking();
        wizard.add_folder("/srv/gone".to_string());
        wizard.dispatch_queued(&tx);
        wizard.apply(Done::Ping(Err(ApiError::Network("refused".into()))));
        wizard.apply(missing());
        assert!(line(&mut wizard).starts_with("! could not reach the server"), "{}", line(&mut wizard));

        let (mut wizard, tx, rx) = asking();
        wizard.apply(Done::Ping(Ok(Ok(Vec::new()))));
        wizard.add_folder("/srv/gone".to_string());
        wizard.dispatch_queued(&tx);
        wizard.apply(missing());
        assert!(line(&mut wizard).starts_with("! media: not found on this machine"), "{}", line(&mut wizard));
        wizard.add_folder("/srv/kept".to_string());
        assert!(line(&mut wizard).starts_with("! gone: not found on this machine"), "{}", line(&mut wizard));
        wizard.act(Act::RemoveAt(0));
        assert_eq!(line(&mut wizard), "", "gone with its folder");

        wizard.add_folder("/srv/gone".to_string());
        wizard.act(Act::ContinueFolders);
        let went = vec![pair("kept", "/srv/kept"), pair("gone", "/srv/gone")];
        assert_eq!(sent(&mut wizard, &tx, &rx), std::slice::from_ref(&went));
        wizard.apply(missing());
        assert!(wizard.said().is_some_and(|(_, gold)| gold));
        wizard.screen = Screen::Extras;
        assert_eq!(wizard.said(), None, "no other page's");
        wizard.screen = Screen::Folders;
        wizard.apply(Done::FoldersCommitted { committed: went, error: None });
        assert_eq!(wizard.screen, Screen::Extras);
        wizard.act(Act::BackToFolders);
        assert_eq!(wizard.said(), None);
    }

    #[test]
    fn validate_path_tells_dirs_from_files_from_nothing() {
        let base = std::env::temp_dir().join(format!("wiz-vp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("real")).unwrap();
        std::fs::write(base.join("song.mp3"), b"x").unwrap();
        let (check, canonical) = validate_path(base.join("real").to_str().unwrap());
        assert_eq!(check, FolderCheck::Ok);
        assert!(canonical.is_some());
        let (check, _) = validate_path(base.join("song.mp3").to_str().unwrap());
        assert_eq!(check, FolderCheck::NotADir);
        let (check, _) = validate_path(base.join("ghost").to_str().unwrap());
        assert_eq!(check, FolderCheck::Missing);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn local_listing_returns_sorted_dirs_and_says_why_it_cannot() {
        let base = std::env::temp_dir().join(format!("wiz-ll-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("beta")).unwrap();
        std::fs::create_dir_all(base.join("Alpha")).unwrap();
        std::fs::write(base.join("a-file.txt"), b"x").unwrap();
        let listing = local_list(base.to_str().unwrap()).expect("listing");
        let names: Vec<_> = listing.directories.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "beta"], "dirs only, case-insensitive order");
        assert!(local_list("").is_err());
        assert!(local_list("/definitely/not/a/real/dir").is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_typed_tilde_expands_to_the_local_home_immediately() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.modal = Modal::PathEntry(PathDraft { text: "~/Mu".into(), ..PathDraft::default() });
        wizard.refresh_completion();
        let home = local_home().expect("test env has a home");
        let home = home.trim_end_matches(['/', '\\']).to_string();
        let Modal::PathEntry(draft) = &wizard.modal else { panic!() };
        assert_eq!(draft.text.value(), format!("{home}/Mu"));
        assert_eq!(
            draft.text.cursor(),
            draft.text.value().chars().count(),
            "cursor keeps its distance from the end"
        );
        assert_eq!(draft.listed_for, format!("{home}/"));
        assert!(
            matches!(&wizard.queued, Some(Op::Complete(d)) if *d == format!("{home}/")),
            "the expanded dir is what gets listed"
        );

        // A BARE ~ gains its separator (the platform's own): the preview
        // lands INSIDE the home, not in its parent directory.
        let sep = if home.contains('\\') { '\\' } else { '/' };
        wizard.modal = Modal::PathEntry(PathDraft { text: "~".into(), ..PathDraft::default() });
        wizard.refresh_completion();
        let Modal::PathEntry(draft) = &wizard.modal else { panic!() };
        assert_eq!(draft.text.value(), format!("{home}{sep}"));
        assert_eq!(draft.listed_for, format!("{home}{sep}"));
        assert_eq!(draft.text.cursor(), draft.text.value().chars().count());
    }

    #[test]
    fn doubled_separators_collapse_as_typed() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        // Typing `/` right after the tilde expansion's own separator.
        wizard.modal = Modal::PathEntry(PathDraft { text: "/home/anna//".into(), ..PathDraft::default() });
        wizard.refresh_completion();
        let Modal::PathEntry(draft) = &wizard.modal else { panic!() };
        assert_eq!(draft.text.value(), "/home/anna/");
        assert_eq!(draft.text.cursor(), draft.text.value().chars().count());
        // A UNC lead survives; inner doubles still collapse.
        wizard.modal =
            Modal::PathEntry(PathDraft { text: r"\\server\music\\rock".into(), ..PathDraft::default() });
        wizard.refresh_completion();
        let Modal::PathEntry(draft) = &wizard.modal else { panic!() };
        assert_eq!(draft.text.value(), r"\\server\music\rock");
    }

    #[test]
    fn an_empty_input_suggests_nothing() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.modal = Modal::PathEntry(PathDraft {
            listed_for: "~".to_string(),
            entries: vec!["Music".to_string()],
            ..PathDraft::default()
        });
        wizard.refresh_completion();
        assert!(wizard.queued.is_none(), "no listing for an empty input");
        let Modal::PathEntry(draft) = &wizard.modal else { panic!() };
        assert!(draft.entries.is_empty() && draft.suggestion_count() == 0);
    }

    #[test]
    fn a_failed_listing_for_the_current_dir_is_said_and_a_late_one_stays_quiet() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.modal = Modal::PathEntry(PathDraft {
            text: "/music/x".into(),
            listed_for: "/music/".to_string(),
            ..PathDraft::default()
        });
        // A failure for a dir the user already typed past: quiet.
        wizard.apply(Done::Completed {
            dir: "/mus/".to_string(),
            listing: Err("no route to host".to_string()),
        });
        let Modal::PathEntry(draft) = &wizard.modal else { panic!() };
        assert!(draft.error.is_none());
        // A failure for the CURRENT dir-part: said out loud.
        wizard.apply(Done::Completed {
            dir: "/music/".to_string(),
            listing: Err("no route to host".to_string()),
        });
        let Modal::PathEntry(draft) = &wizard.modal else { panic!() };
        let said = draft.error.as_deref().expect("the failure must be visible");
        assert!(said.contains("/music/") && said.contains("no route to host"));
    }

    #[test]
    fn extras_cursor_is_keyboard_only_and_creating_the_admin_locks_back() {
        // AdminCreated(Ok) below runs remember_session, which LOADS AND
        // SAVES the config file — without holding the config scratch this
        // test wrote "127.0.0.1:9" into whichever directory the env var
        // pointed at: another test's scratch when one was live (the
        // observed parallel flake), and the developer's REAL config when
        // none was. Every test that crosses config takes the same lock.
        let scratch = crate::config::testing::Scratch::new("setup-admin-created");
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.screen = Screen::Extras;
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        // Click-toggle never selects; Space without a cursor is a no-op.
        wizard.act(Act::Toggle(1));
        assert!(wizard.extras[1] && wizard.extras_sel.is_none());
        handle_key(&mut wizard, key(KeyCode::Char(' ')));
        assert!(wizard.extras[1]);
        // Arrows pick the cursor up; Space toggles under it.
        handle_key(&mut wizard, key(KeyCode::Down));
        assert_eq!(wizard.extras_sel, Some(0));
        handle_key(&mut wizard, key(KeyCode::Char(' ')));
        assert!(!wizard.extras[0], "the default-on updates card toggled off");
        // Esc walks back to the folders screen (extras is step 2 now).
        handle_key(&mut wizard, key(KeyCode::Esc));
        assert_eq!(wizard.screen, Screen::Folders);
        // Skip completes setup as public mode…
        wizard.screen = Screen::Login;
        wizard.act(Act::SkipLogin);
        wizard.act(Act::SkipConfirm);
        assert!(wizard.public);
        assert_eq!(wizard.screen, Screen::Done, "skip finishes the flow");
        // …and creating the admin instead would have ended public mode, and
        // the question about it.
        wizard.modal = Modal::SkipWarning;
        wizard.apply(Done::AdminCreated(Ok("tok".to_string())));
        assert!(!wizard.public, "an account ends public mode");
        assert_eq!(wizard.modal, Modal::None, "there is nothing left to ask");
        assert_eq!(wizard.screen, Screen::Done);
        // The session write landed INSIDE the scratch — the tripwire for
        // the guard above ever being removed.
        let saved = std::fs::read_to_string(scratch.dir.join("config.toml"))
            .expect("remember_session wrote into the scratch");
        assert!(saved.contains("127.0.0.1:9"));
    }

    #[test]
    fn going_back_and_continuing_recommits_only_the_new_folders() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.add_folder("/media/a".to_string());
        wizard.folders[0].committed = true;
        wizard.screen = Screen::Login;
        wizard.act(Act::BackToFolders);
        assert_eq!(wizard.screen, Screen::Folders);
        wizard.add_folder("/media/b".to_string());
        wizard.queued = Some(Op::CommitFolders);
        let (tx, rx) = std::sync::mpsc::channel();
        assert_eq!(sent(&mut wizard, &tx, &rx), [[pair("b", "/media/b")]], "only the NEW folder goes to the server");
    }

    #[test]
    fn renames_run_on_the_line_editor_with_the_vpath_charset_gate() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.add_folder("/tmp/music".to_string());
        wizard.act(Act::RenameFolder(0));
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        // Mid-line cursor editing; uppercase folds at the gate.
        handle_key(&mut wizard, key(KeyCode::Left));
        handle_key(&mut wizard, key(KeyCode::Left));
        handle_key(&mut wizard, key(KeyCode::Char('Z')));
        // Illegal characters are dropped whole.
        handle_key(&mut wizard, key(KeyCode::Char(' ')));
        handle_key(&mut wizard, key(KeyCode::Char('!')));
        let (row, draft) = wizard.editing.as_ref().unwrap();
        assert_eq!(*row, 0);
        assert_eq!(draft.value(), "medzia");
        assert_eq!(draft.cursor(), 4, "the cursor sits after the insert");
        handle_key(&mut wizard, key(KeyCode::Enter));
        assert_eq!(wizard.folders[0].name, "medzia");
    }

    #[test]
    fn re_clicking_the_edited_chip_keeps_the_draft_and_blur_commits_it() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.add_folder("/tmp/music".to_string());
        wizard.act(Act::RenameFolder(0));
        assert_eq!(wizard.editing.as_ref().map(|(_, d)| d.value()), Some("media"));
        // Mid-edit draft; clicking the same chip again must not clobber it.
        wizard.editing = Some((0, "vinyl".into()));
        wizard.act(Act::RenameFolder(0));
        assert_eq!(wizard.editing.as_ref().map(|(_, d)| d.value()), Some("vinyl"));
        // The blur path: finish_rename commits, Enter's semantics.
        wizard.finish_rename();
        assert!(wizard.editing.is_none());
        assert_eq!(wizard.folders[0].name, "vinyl");
    }

    #[test]
    fn the_skip_modal_is_a_real_gate() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.screen = Screen::Login;
        wizard.act(Act::SkipLogin);
        assert_eq!(wizard.modal, Modal::SkipWarning);
        assert_eq!(wizard.screen, Screen::Login, "showing the warning must not advance");
        wizard.act(Act::SkipCancel);
        assert_eq!(wizard.modal, Modal::None);
        assert_eq!(wizard.screen, Screen::Login);
        wizard.act(Act::SkipLogin);
        wizard.act(Act::SkipConfirm);
        assert_eq!(wizard.screen, Screen::Done, "login is the last step — skip completes");
        assert!(wizard.public);
    }

    /// A wizard on the login screen, its form filled in, with the op `out`
    /// on its way to the worker, and Create pressed.
    #[allow(clippy::type_complexity)]
    fn creating(out: Option<Op>) -> (Wizard, Sender<(Arc<Client>, Job)>, Receiver<(Arc<Client>, Job)>) {
        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        let (tx, rx) = std::sync::mpsc::channel();
        wizard.screen = Screen::Login;
        (wizard.username, wizard.password, wizard.confirm) = ("anna".into(), "hunter2".into(), "hunter2".into());
        if let Some(op) = out {
            wizard.queue(op, "");
            wizard.dispatch_queued(&tx);
        }
        wizard.act(Act::CreateAdmin);
        wizard.dispatch_queued(&tx);
        (wizard, tx, rx)
    }

    /// How many logins went to the worker since the last look.
    fn logins(jobs: &Receiver<(Arc<Client>, Job)>) -> usize {
        jobs.try_iter().filter(|(_, job)| matches!(job, Job::Admin { .. })).count()
    }

    /// The login on its way to the server, Back and Skip do nothing: the
    /// server makes it whatever is pressed, and its answer goes on to Done.
    /// It took the screen from under someone who had gone back to add a
    /// folder, which was never sent, and turned public mode off again.
    /// Nor does a second Create wait behind the first: where the first one
    /// failed, that answer sent it by itself.
    #[test]
    fn while_the_login_is_on_its_way_back_skip_and_create_do_nothing() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        for act in [Act::BackToExtras, Act::SkipLogin, Act::SkipConfirm, Act::CreateAdmin] {
            let (mut wizard, tx, rx) = creating(None);
            assert_eq!(logins(&rx), 1);
            wizard.act(act.clone());
            assert_eq!((wizard.screen, &wizard.modal, wizard.public), (Screen::Login, &Modal::None, false), "{act:?}");
            assert_eq!(wizard.busy.as_deref(), Some(&*t!("busy.creating_login")), "{act:?}");
            wizard.dispatch_queued(&tx);
            wizard.apply(Done::AdminCreated(Err(ApiError::Network("timed out".into()))));
            wizard.dispatch_queued(&tx);
            assert_eq!(logins(&rx), 0, "{act:?}: not made a second time");
            assert!(wizard.busy.is_none() && wizard.note.as_ref().is_some_and(|(_, err)| *err), "{act:?}: the failure stands");
            // And then they are what they were.
            wizard.act(Act::BackToExtras);
            assert_eq!(wizard.screen, Screen::Extras, "{act:?}");
        }
    }

    /// A login that still waits for its turn, behind a look at the scan, is
    /// taken back by Back, and by Skip as its question opens: nothing was
    /// sent yet, and what was asked for last is what counts. It went all the
    /// same, and its answer took the screen.
    #[test]
    fn a_login_that_waits_its_turn_is_taken_back_by_back_and_by_skip() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        for (act, screen, modal) in
            [(Act::BackToExtras, Screen::Extras, Modal::None), (Act::SkipLogin, Screen::Login, Modal::SkipWarning)]
        {
            let (mut wizard, tx, rx) = creating(Some(Op::PollProgress));
            assert_eq!((logins(&rx), wizard.queued.clone()), (0, Some(Op::CreateAdmin)), "it waits");
            wizard.act(act.clone());
            assert_eq!((wizard.screen, &wizard.modal), (screen, &modal), "{act:?}");
            assert!(wizard.busy.is_none(), "{act:?}: nothing is being made");
            wizard.apply(Done::Progress(Ok(ProgressReport::Idle)));
            wizard.dispatch_queued(&tx);
            assert_eq!(logins(&rx), 0, "{act:?}");
        }
    }

    #[test]
    fn create_admin_validates_before_touching_the_network() {
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        wizard.screen = Screen::Login;
        wizard.act(Act::CreateAdmin);
        assert!(wizard.queued.is_none(), "empty form must not queue a server call");
        wizard.username = "anna".into();
        wizard.password = "hunter2".into();
        wizard.confirm = "hunter3".into();
        wizard.act(Act::CreateAdmin);
        assert!(wizard.queued.is_none(), "mismatched passwords must not queue");
        wizard.confirm = "hunter2".into();
        wizard.act(Act::CreateAdmin);
        assert!(matches!(wizard.queued, Some(Op::CreateAdmin)));
    }

    /// The folders table under the path modal: a press where its bar
    /// stands neither steps nor holds an arrow nor drags the thumb (the
    /// screen beneath a modal is inert, its bar dropped with every rect it
    /// registered before the modal draws), and the modal, which no press
    /// outside it closes, stays up. With the modal gone the bar answers
    /// again.
    #[test]
    fn a_press_on_the_folders_bar_under_the_path_modal_arms_nothing() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let mut wizard = Wizard::new(client);
        for i in 0..40 {
            wizard.folders.push(folder(&format!("/srv/music/{i:02}")));
        }
        sync_names(&mut wizard.folders, &[]);
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        let mut draw = |wizard: &mut Wizard| {
            terminal.draw(|frame| render(frame, wizard)).unwrap();
            terminal.backend().buffer().clone()
        };
        let buf = draw(&mut wizard);
        let (x, up) = (0..buf.area.width)
            .flat_map(|x| (0..buf.area.height - 1).map(move |y| (x, y)))
            .find(|&(x, y)| buf[(x, y)].symbol() == "▲" && matches!(buf[(x, y + 1)].symbol(), "█" | "│"))
            .expect("the table's bar");
        let down = (up + 1..buf.area.height).find(|&y| buf[(x, y)].symbol() == "▼").expect("its ▼");
        let track = (up + down) / 2;
        wizard.tscroll = 10;
        let wait = || std::thread::sleep(kit::ARROW_DELAY + Duration::from_millis(30));

        // ▲ under the path modal: nothing beneath takes the press.
        wizard.modal = Modal::PathEntry(PathDraft::default());
        draw(&mut wizard);
        assert!(press(&mut wizard, Position::new(x, up)).is_none());
        assert!(matches!(wizard.modal, Modal::PathEntry(_)), "the modal stays up");
        assert!(!wizard.ui.holding_bar(), "and the arrow beneath held nothing");
        wait();
        assert!(wizard.ui.hold_action().is_none(), "so nothing repeats");
        wizard.ui.release();

        // The track under the modal: no jump, no thumb.
        press(&mut wizard, Position::new(x, track));
        assert!(wizard.ui.drag_action(Position::new(x, down - 1)).is_none(), "no thumb follows the hand");
        wizard.ui.release();
        assert_eq!(wizard.tscroll, 10, "the table never moved");

        // The modal gone, ▲ steps and repeats, and the track jumps and
        // drags the thumb.
        wizard.act(Act::PathCancel);
        draw(&mut wizard);
        press(&mut wizard, Position::new(x, up));
        assert_eq!(wizard.tscroll, 9);
        assert!(wizard.ui.holding_bar());
        wait();
        let repeat = wizard.ui.hold_action().expect("the repeat");
        wizard.act(repeat);
        assert_eq!(wizard.tscroll, 8);
        wizard.ui.release();
        draw(&mut wizard);
        press(&mut wizard, Position::new(x, up + 1));
        assert_eq!(wizard.tscroll, 0, "the track's first cell is the top");
        let thumb = wizard.ui.drag_action(Position::new(x, down - 1)).expect("the thumb follows the hand");
        wizard.act(thumb);
        assert!(wizard.tscroll > 10, "down the table");
        wizard.ui.release();
    }

    /// A TestBackend with the loop's error type, as the GUI's tests have
    /// one: the frame half is generic over backends that fail as io does
    /// (the terminal's and the window's), and a TestBackend never fails.
    pub(super) struct IoTest(pub(super) ratatui::backend::TestBackend);

    impl ratatui::backend::Backend for IoTest {
        type Error = std::io::Error;

        fn draw<'a, I>(&mut self, content: I) -> std::io::Result<()>
        where
            I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
        {
            self.0.draw(content).map_err(|never| match never {})
        }
        fn hide_cursor(&mut self) -> std::io::Result<()> {
            self.0.hide_cursor().map_err(|never| match never {})
        }
        fn show_cursor(&mut self) -> std::io::Result<()> {
            self.0.show_cursor().map_err(|never| match never {})
        }
        fn get_cursor_position(&mut self) -> std::io::Result<Position> {
            self.0.get_cursor_position().map_err(|never| match never {})
        }
        fn set_cursor_position<P: Into<Position>>(&mut self, at: P) -> std::io::Result<()> {
            self.0.set_cursor_position(at).map_err(|never| match never {})
        }
        fn clear(&mut self) -> std::io::Result<()> {
            self.0.clear().map_err(|never| match never {})
        }
        fn clear_region(&mut self, kind: ratatui::backend::ClearType) -> std::io::Result<()> {
            self.0.clear_region(kind).map_err(|never| match never {})
        }
        fn size(&self) -> std::io::Result<ratatui::layout::Size> {
            self.0.size().map_err(|never| match never {})
        }
        fn window_size(&mut self) -> std::io::Result<ratatui::backend::WindowSize> {
            self.0.window_size().map_err(|never| match never {})
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush().map_err(|never| match never {})
        }
    }

    /// The loop's two ends as a test holds them: the worker's inbox, kept
    /// so a dispatch lands somewhere, and its outbox, kept so the frame
    /// half never sees the worker gone.
    struct Wires {
        to_worker: Sender<(Arc<Client>, Job)>,
        jobs: Receiver<(Arc<Client>, Job)>,
        done: Sender<Done>,
        from_worker: Receiver<Done>,
    }

    fn wires() -> Wires {
        let (to_worker, jobs) = std::sync::mpsc::channel();
        let (done, from_worker) = std::sync::mpsc::channel();
        Wires { to_worker, jobs, done, from_worker }
    }

    /// One frame half on a 100×30 test terminal, its pointer asks
    /// recorded; the wait it answered.
    fn frame_once(wizard: &mut Wizard, wires: &Wires, asked: &mut Vec<bool>) -> Duration {
        let mut terminal =
            ratatui::Terminal::new(IoTest(ratatui::backend::TestBackend::new(100, 30))).unwrap();
        frame(&mut terminal, wizard, &mut |hand| asked.push(hand), &wires.to_worker, &wires.from_worker)
            .unwrap()
    }

    /// Draw the wizard into a 100×30 test terminal; the cells it drew.
    pub(super) fn draw_100x30(wizard: &mut Wizard) -> ratatui::buffer::Buffer {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| render(frame, wizard)).unwrap();
        terminal.backend().buffer().clone()
    }

    /// Where the click for `act` was registered in the frame just drawn.
    pub(super) fn click_rect(wizard: &Wizard, act: Act) -> Rect {
        wizard.ui.clicks.iter().find(|(_, a)| *a == act).map(|(rect, _)| *rect).expect("the control")
    }

    /// The text of one row of a drawn buffer, a wide character's hidden
    /// cell left out.
    pub(super) fn row_text(buf: &ratatui::buffer::Buffer, y: u16) -> String {
        let mut text = String::new();
        let mut x = 0;
        while x < buf.area.width {
            let symbol = buf[(x, y)].symbol();
            text.push_str(symbol);
            x += (kit::width(symbol) as u16).max(1);
        }
        text
    }

    /// The wizard's three fields note their caret's cell, the way the
    /// admin rooms' and the GUI's do, which is what a window reads to give
    /// a field its paste and its input method: the login field with the
    /// keyboard, the rename chip inside its bracket, and the path modal's
    /// line, drawn after the page beneath was made inert. A modal with no
    /// field of its own takes the keys, and the note with them. The lines
    /// are the ones the terminal always drew while nothing composes; a
    /// composition draws in the focused field, as marks in a secret one.
    #[test]
    fn the_focused_field_notes_its_caret_and_a_modal_clears_it() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let caret_marks = ["▏", "│"];
        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        wizard.screen = Screen::Login;
        wizard.field = LoginField::Password;
        wizard.password = "hunter2".into();
        let buf = draw_100x30(&mut wizard);
        let card = click_rect(&wizard, Act::Focus(LoginField::Password));
        let field = Position { x: card.x + 1, y: card.y + 1 };
        let caret = Position { x: field.x + 7, y: field.y };
        assert_eq!(wizard.ui.caret_at(), Some(caret), "the field's cell plus the cursor");
        assert!(caret_marks.contains(&buf[caret].symbol()), "the caret is drawn where it is noted");
        assert_eq!(buf[(field.x, field.y)].symbol(), "•", "the line starts at the field's cell");
        // Mid-line, the note follows the cursor.
        handle_key(&mut wizard, KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        handle_key(&mut wizard, KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        draw_100x30(&mut wizard);
        assert_eq!(wizard.ui.caret_at(), Some(Position { x: field.x + 5, y: field.y }));

        // The skip warning has no field: the keys are the modal's.
        wizard.modal = Modal::SkipWarning;
        draw_100x30(&mut wizard);
        assert_eq!(wizard.ui.caret_at(), None);

        // The path modal's own field has them, drawn after the page beneath
        // was made inert.
        let draft = PathDraft { text: Input::new("abc".into()), ..PathDraft::default() };
        wizard.modal = Modal::PathEntry(draft);
        let buf = draw_100x30(&mut wizard);
        let at = wizard.ui.caret_at().expect("the modal's field notes its caret");
        assert_eq!(
            [(at.x - 3, at.y), (at.x - 2, at.y), (at.x - 1, at.y)].map(|cell| buf[cell].symbol()),
            ["a", "b", "c"],
            "three in from where the line starts"
        );
        assert!(caret_marks.contains(&buf[at].symbol()));
        wizard.modal = Modal::None;

        // The rename chip notes inside its bracket.
        wizard.screen = Screen::Folders;
        wizard.add_folder("/tmp/music".to_string());
        wizard.act(Act::RenameFolder(0));
        let buf = draw_100x30(&mut wizard);
        let chip = click_rect(&wizard, Act::RenameFolder(0));
        assert_eq!(buf[(chip.x, chip.y)].symbol(), "[");
        let at = Position { x: chip.x + 1 + "media".len() as u16, y: chip.y };
        assert_eq!(wizard.ui.caret_at(), Some(at));
        assert!(caret_marks.contains(&buf[at].symbol()));
        wizard.finish_rename();
        draw_100x30(&mut wizard);
        assert_eq!(wizard.ui.caret_at(), None, "no field, no note");

        // An input method's composition draws in the focused field, the
        // caret after it, and as marks in a secret one: never in clear.
        wizard.screen = Screen::Login;
        wizard.field = LoginField::Username;
        wizard.username = "ab".into();
        wizard.ui.set_composition("日本");
        let buf = draw_100x30(&mut wizard);
        let card = click_rect(&wizard, Act::Focus(LoginField::Username));
        let row = row_text(&buf, card.y + 1);
        assert!(row.contains("ab日本"), "{row}");
        let at = Position { x: card.x + 1 + 2 + 4, y: card.y + 1 };
        assert_eq!(wizard.ui.caret_at(), Some(at), "after the composition's four cells");
        wizard.field = LoginField::Password;
        let buf = draw_100x30(&mut wizard);
        let card = click_rect(&wizard, Act::Focus(LoginField::Password));
        let row = row_text(&buf, card.y + 1);
        // The cursor sat two from the end: the composition's two marks
        // went in there, and the caret after them.
        assert_eq!(row.matches('•').count(), 7 + 2, "the value's marks and the composition's: {row}");
        assert_eq!(wizard.ui.caret_at(), Some(Position { x: card.x + 1 + 5 + 2, y: card.y + 1 }));
        assert!((0..buf.area.height).all(|y| !row_text(&buf, y).contains('日')), "never in clear");
    }

    /// The loop's input half is the terminal loop's match, one event at a
    /// time: Ctrl+C and the Done page's Esc end the wizard, a resize and a
    /// paste ask nothing of it, and a press on a control drawn last frame
    /// does what the control does. The frame half tells its pointer of
    /// the hand only when it changes, over what the frame just drew.
    #[test]
    fn the_loop_halves_compose() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let key = |code, modifiers| TermEvent::Key(KeyEvent::new(code, modifiers));
        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        assert!(matches!(
            input(&mut wizard, key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Outcome::Quit)
        ));
        wizard.screen = Screen::Done;
        assert!(matches!(input(&mut wizard, key(KeyCode::Esc, KeyModifiers::NONE)), Some(Outcome::Quit)));

        wizard.screen = Screen::Login;
        wizard.username = "anna".into();
        assert!(input(&mut wizard, TermEvent::Resize(80, 24)).is_none());
        assert!(input(&mut wizard, TermEvent::Paste("hunter2".into())).is_none());
        assert_eq!(
            (wizard.screen, &wizard.modal, wizard.username.value(), wizard.password.value()),
            (Screen::Login, &Modal::None, "anna", ""),
            "neither changed anything"
        );

        draw_100x30(&mut wizard);
        let skip = click_rect(&wizard, Act::SkipLogin);
        let at = Position { x: skip.x, y: skip.y };
        assert_eq!(wizard.ui.hit(at), Some(Act::SkipLogin));
        let press = TermEvent::Mouse(ratatui::crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: at.x,
            row: at.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(input(&mut wizard, press).is_none());
        assert_eq!(wizard.modal, Modal::SkipWarning, "the press did what Skip does");

        // The hand: asked for once when the pointer comes to rest over a
        // control, not again while it stays, and let go once it leaves.
        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        let wires = wires();
        let mut asked = Vec::new();
        assert_eq!(frame_once(&mut wizard, &wires, &mut asked), POLL);
        assert!(asked.is_empty(), "the arrow is where the loop starts");
        let add = click_rect(&wizard, Act::BrowseNative);
        wizard.ui.pointer = Some(Position { x: add.x + 1, y: add.y + 1 });
        frame_once(&mut wizard, &wires, &mut asked);
        frame_once(&mut wizard, &wires, &mut asked);
        assert_eq!(asked, [true]);
        wizard.ui.pointer = Some(Position { x: 0, y: 29 });
        frame_once(&mut wizard, &wires, &mut asked);
        assert_eq!(asked, [true, false]);
    }

    /// The wizard in Apple Terminal (the kit's `EchoFilter`): a card's
    /// click comes as an instant pair and toggles it, and the release's
    /// echo pair on the same card toggles nothing back; outside the
    /// dialect the same events are two clicks.
    #[test]
    fn in_apple_terminal_a_cards_click_toggles_it_once() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        for apple in [true, false] {
            let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
            wizard.screen = Screen::Extras;
            wizard.ui.set_echo_dialect(apple);
            draw_100x30(&mut wizard);
            let card = click_rect(&wizard, Act::Toggle(1));
            let at = Position { x: card.x + 1, y: card.y };
            let event = |kind| {
                TermEvent::Mouse(ratatui::crossterm::event::MouseEvent { kind, column: at.x, row: at.y, modifiers: KeyModifiers::NONE })
            };
            let was = wizard.extras[1];
            for _ in 0..2 {
                assert!(input(&mut wizard, event(MouseEventKind::Down(MouseButton::Left))).is_none());
                assert!(input(&mut wizard, event(MouseEventKind::Up(MouseButton::Left))).is_none());
                draw_100x30(&mut wizard);
            }
            let want = if apple { !was } else { was };
            assert_eq!(wizard.extras[1], want, "apple {apple}: the pair, then its echo");
        }
    }

    /// The scan's progress is re-asked every PROGRESS_EVERY on the
    /// wizard's own pages after the folders, and the frame half that queues
    /// the ask wants the next frame now, the terminal loop's `continue`
    /// before there were halves; the frame after sends it. The standalone
    /// Quick Connect page never asks, and anything else waits POLL. A
    /// worker's answer is folded in by the next frame.
    #[test]
    fn the_frame_half_asks_for_an_immediate_redraw_when_progress_is_due() {
        let _guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        let overdue = || Instant::now() - PROGRESS_EVERY - Duration::from_millis(1);
        let wires = wires();
        let mut asked = Vec::new();
        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        wizard.screen = Screen::Extras;
        assert_eq!(frame_once(&mut wizard, &wires, &mut asked), POLL, "not due yet");
        wizard.last_poll = overdue();
        assert_eq!(frame_once(&mut wizard, &wires, &mut asked), Duration::ZERO);
        assert_eq!(wizard.queued, Some(Op::PollProgress));
        // In flight, no second ask goes. The window (no gate: it draws
        // every pass) waits its poll; the terminal, whose idle passes skip
        // their draw, waits briskly for the answer (`kit::pace`).
        assert_eq!(frame_once(&mut wizard, &wires, &mut asked), POLL, "in flight: no second ask");
        wizard.gate = true;
        assert!(frame_once(&mut wizard, &wires, &mut asked) <= crate::kit::pace::BRISK, "the terminal: brisk");
        wizard.gate = false;
        assert_eq!(wizard.queued, None, "still no second ask");
        let (_, job) = wires.jobs.try_recv().expect("the frame after sent it");
        assert!(matches!(job, Job::Plain(Op::PollProgress)));
        assert!(wires.jobs.try_recv().is_err(), "and only the one");

        let mut wizard = Wizard::new(Client::new("http://127.0.0.1:9").expect("client"));
        wizard.standalone = true;
        wizard.screen = Screen::Done;
        wizard.last_poll = overdue();
        assert_eq!(frame_once(&mut wizard, &wires, &mut asked), POLL);
        assert_eq!(wizard.queued, None, "the standalone page never polls");

        let status = crate::api::types::IrohStatus {
            enabled: true,
            qr: Some("ticket".to_string()),
            ..Default::default()
        };
        wires.done.send(Done::Iroh(Ok(status))).unwrap();
        assert!(wizard.qr.is_none());
        frame_once(&mut wizard, &wires, &mut asked);
        assert!(wizard.qr.is_some(), "the next frame applied the answer");
        assert!(wizard.note.is_none(), "and never found the worker gone");
    }
}
