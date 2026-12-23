//! The interactive terminal player: terminal setup and the event loop.
//!
//! The loop does three things per pass — dispatch pending effects to the
//! workers, draw if anything changed, then fold in whatever input or worker
//! events arrived. All the decisions live in [`app`].

pub mod app;
pub mod art;
pub mod canvas;
pub mod graphics;
pub mod keymap;
pub mod ui;
pub mod viz;
pub mod worker;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

#[cfg(not(target_arch = "wasm32"))]
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event as TermEvent, KeyEventKind,
    MouseButton, MouseEventKind,
};
#[cfg(not(target_arch = "wasm32"))]
use ratatui::crossterm::execute;
#[cfg(not(target_arch = "wasm32"))]
use ratatui::layout::Rect;

use crate::config;
use app::App;
#[cfg(not(target_arch = "wasm32"))]
use app::Effect;
#[cfg(not(target_arch = "wasm32"))]
use worker::{ApiCmd, AudioCmd, Event};

/// How long to wait for a key before the next pass anyway: the resolution of
/// every timer the loop keeps, and the longest a new status — the progress
/// bar's next step — waits to reach the screen.
const POLL: Duration = Duration::from_millis(100);

/// The same, while something is being drawn from the audio itself. Ten frames
/// a second is fine for a progress bar and visibly steppy for a waveform, and
/// this is the only screen that earns the extra wakeups.
const POLL_DRAWING_AUDIO: Duration = Duration::from_millis(33);

/// How often the spinner steps. Off the wall clock rather than the draw count,
/// so it turns at one speed whether the loop is idle or churning.
#[cfg(not(target_arch = "wasm32"))]
const SPIN_EVERY: Duration = Duration::from_millis(90);

/// How long to wait before drawing again, while anything on screen moves.
/// Shared with the replay harness, which has to draw on the same schedule or
/// it measures the app under one it never runs at: anything that moves on a
/// timer sees a different number of frames there than here, and reports a
/// different answer because of it. (The loop skips a frame only when nothing
/// moved, so the frames the harness draws that the loop would not are the
/// same frame again.)
pub(crate) fn poll_interval(app: &App) -> Duration {
    if app.drawing_audio() { POLL_DRAWING_AUDIO } else { POLL }
}

/// Everything remembered about how to start: which server, with what
/// credentials, where we were browsing, and the player's settings.
pub(crate) struct Startup {
    pub server: Option<String>,
    pub token: Option<String>,
    pub username: Option<String>,
    pub last_path: Option<String>,
    pub prefs: config::PlayerPrefs,
    /// The play reporter's file (play-reporting contract, clause 9): owed
    /// plays and a session left behind.
    pub stats: Option<app::stats::StatsSnapshot>,
    /// Pairing code for the remembered server, when it is one reached through
    /// a tunnel. Without it that server cannot be dialled again.
    pub tunnel_code: Option<String>,
    /// A federated peer as the launch server: reached through its parent —
    /// `server` and `token` are the parent's — under its own identity.
    pub peer: Option<(String, i64)>,
    pub server_id: Option<String>,
    /// The chosen entry trusts its own TLS certificate.
    pub self_signed: bool,
    /// The `[keys]` section, unvalidated — the app reports what it can't use.
    pub keys: std::collections::BTreeMap<String, Vec<String>>,
    /// The `[theme]` section, likewise.
    pub theme: config::ThemePrefs,
    /// The `[display]` section — which glyphs the font can be trusted with,
    /// and how much the layout is allowed to spend.
    pub display: config::DisplayPrefs,
    /// Whether to ask the terminal to report the mouse.
    pub mouse: config::MousePrefs,
    /// Every saved server, with its token: what a queued track needs to be
    /// reached from a session on another server (contract clause 30).
    pub servers: Vec<app::KnownServer>,
    /// `--bundled-server`: the installer's own server, seeded into the list
    /// and never offered for removal (contract clauses 50–58).
    pub bundled: Option<String>,
    /// The saved queue, when the setting is on and a readable one exists
    /// (contract clause 40).
    pub queue: Option<app::QueueSnapshot>,
}

/// The saved queue as the config left it — `None` for no file, a file from
/// another shape, or one that would not parse (never a reason to stop
/// the player starting).
#[cfg(not(target_arch = "wasm32"))]
fn load_queue_snapshot() -> Option<app::QueueSnapshot> {
    let text = config::load_queue_file().ok().flatten()?;
    let mut snapshot = serde_json::from_str::<app::QueueSnapshot>(&text).ok()?;
    // The last checkpoint's place, when it belongs to these rows; one that
    // is missing, torn or about other rows leaves theirs standing.
    if let Some(place) = config::load_queue_place_file()
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str::<app::QueuePlace>(&text).ok())
    {
        snapshot.adopt(&place);
    }
    Some(snapshot)
}

/// The play reporter's file as the config left it — `None` for no file,
/// another shape, or one that would not parse.
#[cfg(not(target_arch = "wasm32"))]
fn load_stats_snapshot() -> Option<app::stats::StatsSnapshot> {
    let text = config::load_stats_file().ok().flatten()?;
    serde_json::from_str::<app::stats::StatsSnapshot>(&text).ok()
}

/// The queue as the saver watches it for a change (contract clause 39).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq)]
struct QueueSignature {
    rev: u64,
    rows: usize,
    current: Option<usize>,
    shuffle: bool,
    repeat: app::Repeat,
    held: Option<usize>,
}

/// The open play session as far as a checkpoint of it matters — see
/// [`QueueSaver::stats_progress`].
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq)]
struct StatsProgress {
    played_ms: u64,
    pause_count: u32,
    paused: bool,
    /// `f64::to_bits`, so the whole thing compares exactly.
    max_pos: u64,
    duration_ms: Option<u64>,
}

/// A write of the rows the saver made: the stamp inside it, which a
/// checkpoint's place names, and the file as the drive had it just after.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq)]
struct RowsWrite {
    stamp: u64,
    mark: (u64, std::time::SystemTime),
}

/// Keeps `queue.json` current for the shell (contract clause 39): a write
/// 800 ms after the queue last changed, a checkpoint every ten seconds
/// while playing, a flush on the way out — and the file gone once a queue
/// that existed this session is cleared, or the setting turned off (and
/// written again soon after it is turned back on). The checkpoint writes
/// only the place, beside rows it has not touched since (performance audit
/// #106). Keeps `stats.json` beside it the same way
/// (play-reporting contract, clause 9): the owed plays and the open
/// session, checkpointed.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct QueueSaver {
    signature: QueueSignature,
    /// Every row's server and path, hashed, as a check on the revision:
    /// debug builds only (see [`QueueSaver::tick`]).
    #[cfg(debug_assertions)]
    rows_hash: u64,
    dirty_since: Option<std::time::Instant>,
    last_write: std::time::Instant,
    /// The write of the rows this saver last made, which a checkpoint's
    /// place names. `None` until it has made one: the file the last launch
    /// left is not the queue a restore made of it. And `None` again once
    /// the setting takes the file away.
    rows_written: Option<RowsWrite>,
    stats_signature: u64,
    stats_dirty_since: Option<std::time::Instant>,
    stats_last_write: std::time::Instant,
    /// The open session's progress as the last write of it had it.
    stats_progress: Option<StatsProgress>,
    /// A queue existed this session: only then does an empty one delete
    /// the file — the empty queue a failed restore leaves behind must not
    /// destroy the snapshot it failed to read.
    had_queue: bool,
    /// The setting as last seen, so turning it off deletes the file once
    /// and turning it on writes it again.
    enabled: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl QueueSaver {
    const DEBOUNCE: Duration = Duration::from_millis(800);
    const CHECKPOINT: Duration = Duration::from_secs(10);

    pub(crate) fn new(app: &App) -> Self {
        QueueSaver {
            signature: Self::signature(app),
            #[cfg(debug_assertions)]
            rows_hash: Self::rows_hash(app),
            dirty_since: None,
            last_write: std::time::Instant::now(),
            rows_written: None,
            stats_signature: Self::stats_signature(app),
            stats_dirty_since: None,
            stats_last_write: std::time::Instant::now(),
            stats_progress: None,
            had_queue: !app.queue.items.is_empty(),
            enabled: app.resume_queue,
        }
    }

    /// What a change to the reporter looks like: the owed plays and the
    /// open session's identity.
    fn stats_signature(app: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for owed in &app.stats.outbox {
            owed.play.id.hash(&mut h);
        }
        app.stats.session.as_ref().map(|s| &s.id).hash(&mut h);
        h.finish()
    }

    /// What a recovery reads off the open session (play-reporting clause
    /// 9): the time listened, the pauses, the furthest point, the length.
    fn stats_progress(app: &App) -> Option<StatsProgress> {
        app.stats.session.as_ref().map(|s| StatsProgress {
            played_ms: s.played_ms,
            pause_count: s.pause_count,
            paused: s.paused,
            max_pos: s.max_pos.to_bits(),
            duration_ms: s.duration_ms,
        })
    }

    /// The reporter's file: soon after a change, and every ten seconds
    /// while a session's listening moves so a crash loses little of it. A
    /// session that sits paused is written once more and then left be —
    /// every write after that restamped the file and flushed the drive for
    /// nothing a recovery would read (performance audit #107).
    fn tick_stats(&mut self, app: &App, now: std::time::Instant) {
        let signature = Self::stats_signature(app);
        if signature != self.stats_signature {
            self.stats_signature = signature;
            self.stats_dirty_since.get_or_insert(now);
        }
        let due = match self.stats_dirty_since {
            Some(since) => now.duration_since(since) >= Self::DEBOUNCE,
            None => {
                app.stats.session.is_some()
                    && now.duration_since(self.stats_last_write) >= Self::CHECKPOINT
                    && Self::stats_progress(app) != self.stats_progress
            }
        };
        if due {
            self.write_stats(app);
        }
    }

    fn write_stats(&mut self, app: &App) {
        self.stats_dirty_since = None;
        self.stats_last_write = std::time::Instant::now();
        let saved = match app.stats_snapshot() {
            Some(snapshot) => serde_json::to_string(&snapshot)
                .map_err(|e| e.to_string())
                .and_then(|body| config::save_stats_file(&body)),
            None => config::delete_stats_file(),
        };
        // Only a write that landed is the progress on the drive: one that
        // failed is tried again at the next checkpoint, paused or not.
        self.stats_progress = saved.ok().and(Self::stats_progress(app));
    }

    /// What a change to the queue looks like from outside: the rows — their
    /// revision, which every change to them moves, a tag written in place
    /// included — the playing one, the modes and a held spot. The rows used
    /// to be hashed whole on every pass, 3,000 of them a tenth of a
    /// millisecond each time for an answer that is nearly always "the
    /// same" (performance audit #108).
    fn signature(app: &App) -> QueueSignature {
        QueueSignature {
            rev: app.queue.rev(),
            rows: app.queue.items.len(),
            current: app.queue.current,
            shuffle: app.queue.shuffle,
            repeat: app.queue.repeat,
            held: app.resume_spot.map(|(i, _)| i),
        }
    }

    /// The rows as the old signature saw them: every row's server, peer
    /// and path.
    #[cfg(debug_assertions)]
    fn rows_hash(app: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for item in &app.queue.items {
            item.origin.server.hash(&mut h);
            item.origin.peer.hash(&mut h);
            item.filepath.hash(&mut h);
        }
        h.finish()
    }

    /// Once per loop iteration.
    pub(crate) fn tick(&mut self, app: &App) {
        let now = std::time::Instant::now();
        self.tick_stats(app, now);
        if !app.resume_queue {
            if self.enabled {
                self.enabled = false;
                self.rows_written = None;
                let _ = config::delete_queue_file();
            }
            return;
        }
        if !self.enabled {
            // On again: the rows went with the file, so they are written
            // whole once the debounce passes, playing or not — a checkpoint
            // must never name rows that are no longer on the drive.
            self.enabled = true;
            self.dirty_since.get_or_insert(now);
        }
        let signature = Self::signature(app);
        // The revision is only as good as every writer of the rows moving
        // it — `items` is a public field. A debug build hashes the rows as
        // the saver once did and holds the revision to it, so a writer that
        // forgets fails its tests rather than silently going unsaved.
        #[cfg(debug_assertions)]
        {
            let rows_hash = Self::rows_hash(app);
            debug_assert!(
                rows_hash == self.rows_hash || signature != self.signature,
                "the queue's rows changed without Queue::touch: the saver would not see it"
            );
            self.rows_hash = rows_hash;
        }
        if signature != self.signature {
            self.signature = signature;
            self.dirty_since.get_or_insert(now);
        }
        match self.dirty_since {
            Some(since) => {
                if now.duration_since(since) >= Self::DEBOUNCE {
                    self.write(app);
                }
            }
            None => {
                if app.status.playing
                    && !app.status.paused
                    && !app.queue.items.is_empty()
                    && now.duration_since(self.last_write) >= Self::CHECKPOINT
                {
                    self.checkpoint(app);
                }
            }
        }
    }

    /// Write now — quitting, or the debounce that just elapsed.
    pub(crate) fn flush(&mut self, app: &App) {
        self.write_stats(app);
        if !app.resume_queue {
            return;
        }
        self.write(app);
    }

    /// The rows and their place, borrowed rather than cloned to be written
    /// (performance audit #106), under a fresh stamp.
    fn write(&mut self, app: &App) {
        self.dirty_since = None;
        self.last_write = std::time::Instant::now();
        let stamp = fastrand::u64(..);
        match app.queue_snapshot_ref(Some(stamp)) {
            Some(snapshot) => {
                self.had_queue = true;
                // A read-only config directory costs the next launch its
                // queue and nothing else; the screen is not the place to say so.
                let saved = serde_json::to_string(&snapshot)
                    .map_err(|e| e.to_string())
                    .and_then(|body| config::save_queue_file(&body));
                self.rows_written = saved
                    .ok()
                    .and_then(|()| config::queue_file_mark())
                    .map(|mark| RowsWrite { stamp, mark });
            }
            None if self.had_queue => {
                self.rows_written = None;
                let _ = config::delete_queue_file();
            }
            None => {}
        }
    }

    /// The ten-second checkpoint: nothing about the rows changed since they
    /// were written, only how far into the playing one it is — so only the
    /// place goes out, a few dozen bytes naming those rows, rather than
    /// every row again (performance audit #106). Rows not written yet this
    /// launch are written whole, and so are rows no longer on the drive as
    /// this saver left them — taken away or replaced by another copy of the
    /// player, or by hand; the file's size and time tell, without a read.
    fn checkpoint(&mut self, app: &App) {
        let stamp = match self.rows_written {
            Some(RowsWrite { stamp, mark }) if config::queue_file_mark() == Some(mark) => stamp,
            _ => return self.write(app),
        };
        self.last_write = std::time::Instant::now();
        let (index, position) = app.queue_spot();
        let place = app::QueuePlace { version: app::QUEUE_SNAPSHOT_VERSION, stamp, index, position };
        if let Ok(body) = serde_json::to_string(&place) {
            let _ = config::save_queue_place_file(&body);
        }
    }
}

/// `--bundled-server` on boot (contract clause 51): the packaged server
/// gets an entry when it has none — without credentials, made the default
/// — and an entry it already has is used as it stands, so a default the
/// user chose later keeps standing. Returns the identity the mode guards.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn seed_bundled(config: &mut config::Config, url: &str) -> Option<String> {
    let url = crate::api::server_url::normalize(url).ok()?;
    let known = config.servers.iter().any(|entry| config::same_server(&entry.url, &url));
    if !known {
        // Seeded at the front and, being brand new, as the default; the
        // MRU order sorts itself out from the first session on.
        config::touch_server(config, &url, None);
        config::set_default_server(config, Some(&url));
        if let Err(e) = config::save(config) {
            eprintln!("warning: could not save the bundled server: {e}");
        }
    }
    Some(url)
}

/// The saved servers as the App's queue needs them (contract clause 30):
/// each entry's identity, its token, and whether its certificate is
/// trusted by choice.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn known_servers(
    config: &config::Config,
    credentials: &config::Credentials,
) -> Vec<app::KnownServer> {
    config
        .servers
        .iter()
        .map(|entry| app::KnownServer {
            id: entry.url.clone(),
            name: config::display_name(entry),
            token: config::token_for(credentials, &entry.url),
            username: entry.username.clone(),
            self_signed: entry.self_signed,
            peer: entry.peer.as_ref().map(|p| (p.parent.clone(), p.id)),
            // What a queued row on this server is dialled with, when the
            // session is elsewhere (contract clause 38).
            pairing: if crate::quickconnect::is_tunnel_id(&entry.url) {
                config::pairing_for(credentials, &entry.url)
            } else {
                None
            },
            // Auto DJ's rules for this library (auto-dj contract, clause 51).
            dj: config::DjLibraryOverrides {
                sources_off: entry.dj_sources_off.clone(),
                min_rating: entry.dj_min_rating,
                genre_filter: entry.dj_genre_filter,
                genre_mode: entry.dj_genre_mode.clone(),
                genres: entry.dj_genres.clone(),
                genre_source: entry.dj_genre_source.clone(),
            },
        })
        .collect()
}

/// Resolve the starting point from stored config plus any overrides. Shared
/// with the replay harness so a scripted run begins exactly where the real
/// binary would.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn startup(
    server: Option<String>,
    token: Option<String>,
    bundled: Option<String>,
) -> Startup {
    let (mut config, config_ok) = match config::load() {
        Ok(config) => (config, true),
        Err(e) => {
            // A config we can't read shouldn't stop the player starting; the
            // worst case is being asked where the server is again.
            eprintln!("warning: {e}");
            (config::Config::default(), false)
        }
    };
    // A config that failed to load is never written back — seeding into it
    // would replace a file the user can still fix with a stub.
    let bundled = match bundled {
        Some(url) if config_ok => seed_bundled(&mut config, &url),
        Some(url) => crate::api::server_url::normalize(&url).ok(),
        None => None,
    };
    let credentials = config::load_credentials().unwrap_or_default();

    // `--server nas:3000` gets the same completion the connect screen gives.
    // An address too broken to normalise is passed through untouched, so the
    // connect screen can show it back with the reason.
    let server = server.map(|s| crate::api::server_url::normalize(&s).unwrap_or(s));

    // An explicit --server wins; a stored token is looked up per server, so
    // one is never sent to a host that didn't issue it.
    let chosen = match &server {
        Some(server) => config
            .servers
            .iter()
            .find(|entry| config::same_server(&entry.url, server))
            .cloned()
            .or(Some(config::ServerEntry { url: server.clone(), ..Default::default() })),
        None => config::preferred_server(&config).cloned(),
    };
    // A peer entry is reached through its parent (contract clause 27):
    // the parent's address, token and trust, the peer's own identity and
    // place. Dialled as a URL it was refused at every launch after a
    // session on a peer had made it the most recent entry.
    let mut peer = None;
    let mut server_id = None;
    let chosen = chosen.map(|entry| match &entry.peer {
        Some(link) => {
            let parent = config
                .servers
                .iter()
                .find(|e| config::same_server(&e.url, &link.parent))
                .cloned()
                .unwrap_or_else(|| config::ServerEntry { url: link.parent.clone(), ..Default::default() });
            peer = Some((link.parent.clone(), link.id));
            server_id = Some(entry.url.clone());
            config::ServerEntry { last_path: entry.last_path.clone(), ..parent }
        }
        None => entry,
    });
    let (server, username, last_path, self_signed) = match chosen {
        Some(entry) => (Some(entry.url), entry.username, entry.last_path, entry.self_signed),
        None => (None, None, None, false),
    };
    let token = token
        .or_else(|| server.as_deref().and_then(|url| config::token_for(&credentials, url)));
    let tunnel_code = server
        .as_deref()
        .filter(|s| crate::quickconnect::is_tunnel_id(s))
        .and_then(|id| config::pairing_for(&credentials, id));

    let servers = known_servers(&config, &credentials);
    let queue = if config.player.resume_queue { load_queue_snapshot() } else { None };
    Startup {
        stats: load_stats_snapshot(),
        peer,
        server_id,
        server,
        token,
        username,
        last_path,
        prefs: config.player,
        tunnel_code,
        self_signed,
        keys: config.keys,
        theme: config.theme,
        display: config.display,
        mouse: config.mouse,
        servers,
        bundled,
        queue,
    }
}

/// The bindings a `[keys]` section produces, with anything wrong reported to
/// stderr — which the player can't do mid-draw, but a command can.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn keymap_for(
    keys: &std::collections::BTreeMap<String, Vec<String>>,
) -> keymap::Keymap {
    let (keymap, warnings) = keymap::Keymap::default().with_overrides(keys);
    for warning in &warnings {
        eprintln!("warning: {warning}");
    }
    keymap
}

/// The palette in force, with anything unreadable reported to stderr — which
/// the player cannot do mid-draw, but a start-up path can.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn theme_for(prefs: &config::ThemePrefs) -> ui::Theme {
    let (theme, warnings) = ui::Theme::from_prefs(prefs);
    for warning in &warnings {
        eprintln!("warning: {warning}");
    }
    theme
}

/// The glyph set in force, reporting an unreadable `display.glyphs` the same
/// way an unreadable colour is reported: on stderr, before the terminal is
/// claimed.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn glyphs_for(prefs: &config::DisplayPrefs) -> ui::Glyphs {
    let (glyphs, warnings) = ui::Glyphs::from_prefs(prefs);
    for warning in &warnings {
        eprintln!("warning: {warning}");
    }
    glyphs
}

/// Build the app from a resolved [`Startup`].
///
/// Shared with the replay harness rather than copied into it: a scripted run
/// is only worth anything if it begins exactly where the real binary would,
/// and a second copy of this drifted once already — it kept its own `App`
/// construction and silently stopped restoring tunnel sessions.
pub(crate) fn app_from(start: Startup) -> App {
    app_for(start, false)
}

/// [`app_from`] for a shell that says whether it shows the Seeds sheet: the
/// GUI does, and the lists the file kept load by its rules — every row Stay
/// close kept — so the flag is set before the prefs are read (auto-dj
/// decision 41). The TUI, the web build and the replay harness show none.
pub(crate) fn app_for(start: Startup, seeds_sheet: bool) -> App {
    let mut app = App::new(start.server, start.token, start.username)
        .with_seeds_sheet(seeds_sheet)
        .with_prefs(&start.prefs)
        .with_keys(&start.keys)
        .with_tunnel(start.tunnel_code);
    app.session.self_signed = start.self_signed;
    if let Some(id) = start.server_id {
        app.session.server_id = id;
    }
    app.session.peer = start.peer;
    app.servers = start.servers;
    // The seed rows of a server the app no longer has go, pinned or not (auto-dj clause 66).
    app.seeds_drop_unknown();
    app.bundled_server = start.bundled;
    // After the servers, which decide which rows can come back at all.
    if let Some(snapshot) = start.queue {
        app.restore_queue(snapshot);
    }
    if let Some(snapshot) = start.stats {
        app.restore_stats(snapshot);
    }
    if let Some(path) = start.last_path {
        // Pick up where the last session left off; `start` browses this.
        app.path = path;
    }
    app
}

/// A Startup on `http://host:3000` with nothing remembered but `prefs` —
/// what the startup tests load (rows of a server the app no longer has are
/// dropped at load, so theirs are on that one).
#[cfg(test)]
pub(crate) fn test_startup(prefs: config::PlayerPrefs) -> Startup {
    Startup {
        stats: None,
        peer: None,
        server_id: None,
        server: Some("http://host:3000".into()),
        token: None,
        username: None,
        last_path: None,
        prefs,
        tunnel_code: None,
        self_signed: false,
        keys: Default::default(),
        theme: config::ThemePrefs::default(),
        display: config::DisplayPrefs::default(),
        mouse: config::MousePrefs::default(),
        servers: Vec::new(),
        bundled: None,
        queue: None,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn run(server: Option<String>, token: Option<String>, bundled: Option<String>) -> i32 {
    let start = startup(server, token, bundled);

    let (event_tx, event_rx) = std::sync::mpsc::channel();
    let (audio_tx, tap) = worker::spawn_audio(event_tx.clone());
    let api_tx = worker::spawn_api(event_tx.clone());

    ui::set_theme(theme_for(&start.theme));
    ui::set_glyphs(glyphs_for(&start.display));
    ui::set_sizing(ui::Sizing::from_prefs(&start.display));
    let mouse = start.mouse.enabled;

    let mut app = app_from(start);
    app.tap = Some(tap);
    let pending = app.start();

    // The player's palette is its interface: not subject to NO_COLOR.
    crate::console::keep_colors();
    // ratatui's init, with each frame written whole and shown at once —
    // a resize's clear never painted on its own (`kit::frames`).
    let mut terminal = crate::kit::frames::init();
    // After init and before anything is drawn — not because the query
    // needs raw mode (the crate flips termios itself; graphics-probe calls
    // it cooked and works), but because the alternate screen is already up,
    // so a terminal that answers something unexpected makes its mess
    // somewhere that gets thrown away on restore — and because init's
    // saved state is what cleans up if the query's own restore is lost.
    app.graphics = graphics::Graphics::probe();
    // Asking for mouse reports takes click-drag selection away from the
    // terminal, so a failure to turn it on is not worth refusing to start
    // over — the player is a keyboard app that also answers a pointer.
    if mouse && execute!(std::io::stdout(), EnableMouseCapture).is_err() {
        eprintln!("warning: this terminal would not report the mouse");
    }
    crate::console::claim_terminal();
    push_window_title();

    install_panic_hook();

    let result =
        event_loop(&mut terminal, &mut app, &event_rx, &audio_tx, &api_tx, &event_tx, pending);
    pop_window_title();
    // Still on the alternate screen, where kitty keeps the pictures.
    graphics::release_all();
    if mouse {
        // Left on, the terminal goes on emitting escape sequences at whatever
        // runs next, which looks like the shell has been broken.
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
    }
    ratatui::restore();
    crate::console::release_terminal();

    // The boot line scrolled away under the alternate screen; now that the
    // terminal is a terminal again, say it once more for the person about
    // to go looking for the file.
    if let Some(path) = crate::logging::active() {
        eprintln!("diagnostics were logged to {}", path.display());
    }

    remember(&app);

    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("mstream-player: {e}");
            1
        }
    }
}

/// What a mouse event means, given where on the screen it happened.
///
/// One thing: a click on the progress bar seeks there. The wheel scrolled
/// lists for a while and was taken out again — moving a cursor three rows a
/// notch is not what a wheel feels like it should do, and the lists are
/// already well served by the keys.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn on_mouse(app: &mut App, mouse: event::MouseEvent, area: Rect) -> Vec<Effect> {
    let at = ratatui::layout::Position { x: mouse.column, y: mouse.row };
    // Every event, moves included: the bar lights under the pointer, and
    // that only works if we know where the pointer went.
    app.note_pointer(at);
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            let bar = ui::progress_area(app, area);
            if !bar.contains(at) {
                return Vec::new();
            }
            match ui::seek_target(app, bar.width, mouse.column - bar.x) {
                Some(position) => app.seek_to(position),
                None => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

/// A mouse event as the loop takes it: Apple Terminal's release echo — the
/// second click pair its physical release sends after every click — is
/// dropped whole first (the kit's `EchoFilter`, on only in that terminal),
/// so a click on the bar seeks once, where it was pressed, as it does in
/// every other terminal; then [`on_mouse`].
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn take_mouse(
    app: &mut App,
    echo: &mut crate::kit::EchoFilter,
    mouse: event::MouseEvent,
    area: Rect,
) -> Vec<Effect> {
    let at = ratatui::layout::Position { x: mouse.column, y: mouse.row };
    if echo.swallow(mouse.kind, at) {
        return Vec::new();
    }
    on_mouse(app, mouse, area)
}

/// Write preferences and where we were, on the way out. Saving here rather
/// than on every keystroke keeps a volume nudge from becoming a disk write.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn remember(app: &App) {
    // Never a default here. Startup runs on defaults when the file won't
    // parse, so falling back a second time would write those defaults over a
    // config we only failed to *read* — servers, keys and theme deleted by a
    // typo, on the way out of a session that otherwise went fine. A file too
    // broken to load is the user's to fix; this run just doesn't get saved.
    let mut config = match config::load() {
        Ok(config) => config,
        Err(e) => {
            eprintln!("warning: settings not saved, and the file left as it is — {e}");
            return;
        }
    };
    config.player.adopt(app.prefs());
    adopt_log_level(&mut config, &app);
    // Keyed on the identity, never the endpoint: a tunnel session's loopback
    // port is meaningless by the next run. A peer's is its parent's to list,
    // and no address by itself.
    let id = app.session.server_id.as_str();
    let a_peers = id.starts_with(config::PEER_ID_PREFIX) && !listed(&config, id);
    if !id.is_empty() && !a_peers && !stays_off(app, &config, id) {
        config::touch_server(&mut config, id, app.session.username.clone());
        config::set_last_path(&mut config, id, &app.path);
    }
    if let Err(e) = config::save(&config) {
        eprintln!("warning: could not save settings: {e}");
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn event_loop(
    terminal: &mut crate::kit::frames::PageTerminal,
    app: &mut App,
    events: &Receiver<Event>,
    audio_tx: &Sender<AudioCmd>,
    api_tx: &Sender<ApiCmd>,
    event_tx: &Sender<Event>,
    mut pending: Vec<Effect>,
) -> std::io::Result<()> {
    let mut title = String::new();
    let mut spun = Instant::now();
    let mut saver = QueueSaver::new(app);
    let mut expecting = crate::kit::pace::Expecting::default();
    // Whether anything happened since the last frame that it does not show
    // yet — input, an answer, a timer of the App's — and when it was drawn.
    // A pass with nothing new skips the draw (performance audit #102): a
    // paused player's screen is the same frame ten times a second, each a
    // full render and a diff of every cell for no byte of output.
    let mut dirty = true;
    let mut drawn = Instant::now();
    // The terminal's mouse dialect (Apple Terminal's release echo).
    let mut echo = crate::kit::EchoFilter::new(crate::kit::apple_dialect());
    loop {
        // A save changes what the book knows — a peer just reconciled, a
        // token just signed in for — and the queue's rows resolve against it.
        let saving = pending.iter().any(|e| matches!(e, Effect::SaveSession | Effect::SavePeers { .. }));
        if pending.iter().any(awaits_answer) {
            expecting.arm();
        }
        dispatch(app, &mut pending, audio_tx, api_tx, event_tx);
        if saving && let Ok(fresh) = config::load() {
            let credentials = config::load_credentials().unwrap_or_default();
            app.servers = known_servers(&fresh, &credentials);
            dirty = true;
        }
        saver.tick(app);
        let ticked = app.tick();
        dirty |= !ticked.is_empty();
        pending.extend(ticked);

        if spun.elapsed() >= SPIN_EVERY {
            app.spinner = app.spinner.wrapping_add(1);
            spun = Instant::now();
            // A turn is only news to a frame that shows the spinner.
            dirty |= app.spinner_shown.get();
        }

        // The player spends most of its life behind another window, where the
        // title bar is the only part of it still on screen.
        let wanted = window_title(app);
        if wanted != title {
            set_window_title(&wanted);
            title = wanted;
        }

        if dirty || moving(app) || drawn.elapsed() >= crate::kit::pace::REDRAW_ANYWAY {
            terminal.draw(|frame| ui::render(frame, app))?;
            graphics::release_dropped();
            drawn = Instant::now();
            dirty = false;
        }

        if event::poll(expecting.wait(poll_interval(app)))? {
            dirty = true;
            // Everything already queued is handled before the next draw.
            // Mouse capture arms any-motion tracking, so a sweep of the
            // pointer is one event per cell crossed — serviced one frame
            // apiece, with every keystroke waiting in line behind them.
            let mut inputs = vec![event::read()?];
            while event::poll(Duration::ZERO)? {
                inputs.push(event::read()?);
            }
            for input in collapse_moves(inputs) {
                match input {
                    // Windows reports key releases as well as presses; without
                    // this filter every keystroke would act twice.
                    TermEvent::Key(key) if key.kind == KeyEventKind::Press => {
                        if let Some(action) = app.keymap.action(key, app.input_mode()) {
                            pending.extend(app.handle_action(action));
                        }
                    }
                    // Only arrives when capture is on, so there is nothing to
                    // check here. Where a thing was drawn is worked out from the
                    // screen size rather than remembered by the drawing, which is
                    // what keeps this to a handful of lines.
                    TermEvent::Mouse(mouse) => {
                        let size = terminal.size()?;
                        let area = Rect { x: 0, y: 0, width: size.width, height: size.height };
                        pending.extend(take_mouse(app, &mut echo, mouse, area));
                    }
                    // A resize is also how a tmux reattach announces a new
                    // terminal behind the same tty — one whose image store
                    // never saw kitty's transmit-once upload. Let graphics
                    // re-send where that matters; ratatui handles the
                    // layout side itself.
                    TermEvent::Resize(..) => app.graphics.refresh(),
                    _ => {}
                }
            }
        }

        while let Ok(event) = events.try_recv() {
            // A status that says what the last one said changes nothing on
            // screen: paused or stopped, the audio thread repeats itself
            // every tick.
            let repeat = matches!(&event, Event::Status(status) if *status == app.status);
            let effects = app.apply_event(event);
            dirty |= !repeat || !effects.is_empty();
            pending.extend(effects);
        }

        if app.should_quit {
            dispatch(app, &mut pending, audio_tx, api_tx, event_tx);
            saver.flush(app);
            return Ok(());
        }
    }
}

/// Whether the screen moves on its own, with nothing happening: the
/// visualizer still settling, the log following its file. Every pass draws
/// while it does, as every pass did before frames could be skipped — both
/// advance inside the drawing.
#[cfg(not(target_arch = "wasm32"))]
fn moving(app: &App) -> bool {
    app.drawing_audio() || app.log_view.as_ref().is_some_and(|view| view.follow)
}

/// Runs of pointer moves collapse to where the pointer ended up. The places
/// it passed through between two draws could never have been seen, and each
/// one kept is a full frame of work. Everything else — clicks, keys, and the
/// order they came in — is kept exactly.
#[cfg(not(target_arch = "wasm32"))]
fn collapse_moves(inputs: Vec<TermEvent>) -> Vec<TermEvent> {
    let mut kept: Vec<TermEvent> = Vec::with_capacity(inputs.len());
    for input in inputs {
        if let TermEvent::Mouse(now) = &input
            && now.kind == MouseEventKind::Moved
            && let Some(TermEvent::Mouse(last)) = kept.last_mut()
            && last.kind == MouseEventKind::Moved
        {
            *last = *now;
            continue;
        }
        kept.push(input);
    }
    kept
}

/// What the terminal's title bar should read. Paused is worth saying, because
/// from outside the window silence and a paused track look the same.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn window_title(app: &App) -> String {
    match &app.now_playing {
        Some(track) if app.status.paused => format!("⏸ {}", track.display_name()),
        Some(track) => format!("▶ {}", track.display_name()),
        None => "mstream-player".to_string(),
    }
}

/// Chain the terminal-cleanup hook in front of whatever hook is current —
/// ratatui's, once init has run. ratatui puts back raw mode and the
/// alternate screen, and nothing else: mouse capture and the pushed window
/// title were turned on outside that pair, so a panic used to drop the
/// shell into a stream of motion escapes wearing our title (audit #31).
/// The audio thread is the exception — its panics are caught and become
/// AudioFailed, so the hook stands back rather than tearing the terminal
/// down under a UI that is still running (audit #32).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if worker::panics_are_caught(std::thread::current().name()) {
            return;
        }
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        // The GUI's Add from YouTube room turns bracketed paste on; off
        // again is harmless where it never was.
        let _ = execute!(std::io::stdout(), ratatui::crossterm::event::DisableBracketedPaste);
        pop_window_title();
        // Still on the alternate screen while the player holds it, and
        // kitty keeps this process's pictures there until the window
        // closes unless told otherwise: the previous hook leaves it.
        if !crate::console::stderr_free() {
            graphics::release_all_panicking();
        }
        crate::console::release_terminal();
        previous(info);
    }));
}

#[cfg(not(target_arch = "wasm32"))]
fn set_window_title(title: &str) {
    use ratatui::crossterm::{execute, terminal::SetTitle};
    let _ = execute!(std::io::stdout(), SetTitle(title));
}

/// The push/set/pop title discipline as one droppable claim, for sessions
/// with a single fixed title (the setup wizard, the QR page) — the player
/// itself calls the pieces directly because its title tracks the playing
/// song. Unwind-safe: a panicking session still restores the title through
/// the drop, same posture as its ground lease.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct WindowTitle;

#[cfg(not(target_arch = "wasm32"))]
impl WindowTitle {
    pub(crate) fn claim(title: &str) -> Self {
        push_window_title();
        set_window_title(title);
        WindowTitle
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for WindowTitle {
    fn drop(&mut self) {
        pop_window_title();
    }
}

/// Save and restore the title the terminal had before us (XTWINOPS 22/23), so
/// quitting doesn't leave the last track's name in the tab. Terminals that
/// don't implement it ignore the sequence, which costs nothing.
#[cfg(not(target_arch = "wasm32"))]
fn push_window_title() {
    use std::io::Write;
    let _ = write!(std::io::stdout(), "\x1b[22;2t");
    let _ = std::io::stdout().flush();
}

#[cfg(not(target_arch = "wasm32"))]
fn pop_window_title() {
    use std::io::Write;
    let _ = write!(std::io::stdout(), "\x1b[23;2t");
    let _ = std::io::stdout().flush();
}

/// Carry the session's chosen log level into a config about to be saved —
/// only a level the user set in Settings, so an environment-forced one
/// never silently becomes configuration. Off writes as empty, which keeps
/// the [log] section out of the file entirely. Native beside its callers:
/// the browser build has no config file to write.
#[cfg(not(target_arch = "wasm32"))]
fn adopt_log_level(config: &mut config::Config, app: &App) {
    // Each switch persists only if this session's Settings actually set it:
    // walking the level under MSTREAM_LOG=1 must not also write `write =
    // true` and turn on disk logging for every run afterwards.
    if let Some(write) = app.chosen_log_write() {
        config.log.write = Some(write);
    }
    if let Some(level) = app.chosen_log_level() {
        config.log.level = level.label().to_string();
    }
}

/// Whether `id` is on the saved list.
#[cfg(not(target_arch = "wasm32"))]
fn listed(config: &config::Config, id: &str) -> bool {
    config.servers.iter().any(|s| config::same_server(&s.url, id))
}

/// Whether `id` was taken off the saved list in this run, and is not on it
/// again. Nothing that is saved by the way puts it back.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn taken_off(app: &App, config: &config::Config, id: &str) -> bool {
    !listed(config, id) && app.unlisted.iter().any(|gone| config::same_server(gone, id))
}

/// Whether `id` is not listed where no pairing code is at hand: one taken
/// off the list, and a tunnel's identity, which would come without its code,
/// become the launch server, and fail every launch.
#[cfg(not(target_arch = "wasm32"))]
fn stays_off(app: &App, config: &config::Config, id: &str) -> bool {
    taken_off(app, config, id) || crate::quickconnect::is_tunnel_id(id) && !listed(config, id)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn save_login(app: &App) -> Result<(), String> {
    let mut config = config::load()?;
    // A peer session's account, token and pairing code are its parent's: the
    // peer entry has none of its own (multi-server clause 26), and one filed
    // under the peer's identity is one the parent's next launch never finds.
    let session = &app.session;
    let owner = session.peer.as_ref().map_or(session.server_id.as_str(), |(parent, _)| parent.as_str());
    let tunnelled = crate::quickconnect::is_tunnel_id(owner);
    // One that opened although its code was taken back is not listed: with
    // no code to go there by, it would fail every launch. Nor is one taken off
    // the list, by an answer that came after.
    let kept = !taken_off(app, &config, owner)
        && (!tunnelled || session.tunnel_code.is_some() || listed(&config, owner));
    if kept {
        config::touch_server(&mut config, owner, session.username.clone());
    }
    config.player.adopt(app.prefs());
    adopt_log_level(&mut config, app);
    config::save(&config)?;
    if !kept {
        return Ok(());
    }

    let mut credentials = config::load_credentials()?;
    config::store_token(&mut credentials, owner, session.token.clone());
    // The pairing code goes in beside the token: both are secrets, and the
    // code is what turns a remembered tunnel identity back into a connection.
    // With none in hand the one saved stays.
    if tunnelled && let Some(code) = &session.tunnel_code {
        config::store_pairing(&mut credentials, owner, Some(code.clone()));
    }
    config::save_credentials(&credentials)
}

/// Whether an effect asks a worker something the screen waits to hear back
/// on: a read of the server, a transport change the next status confirms,
/// a look for servers nearby. While one is out the loop waits briskly, so
/// the answer is drawn within milliseconds of landing rather than at the
/// end of a poll it cannot cut short (`kit::pace`, performance audit #82).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn awaits_answer(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::Api(_)
            | Effect::Discover
            | Effect::Audio(
                AudioCmd::Play { .. } | AudioCmd::Pause | AudioCmd::Resume | AudioCmd::Stop | AudioCmd::Seek(_)
            )
            // A preview clip's commands: the band follows the clip's
            // status and end, which the audio thread sends straight back.
            | Effect::Audio(
                AudioCmd::AsidePlay { .. }
                    | AudioCmd::AsidePause { .. }
                    | AudioCmd::AsideResume { .. }
                    | AudioCmd::AsideStop { .. }
                    | AudioCmd::AsideHold { .. }
            )
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn dispatch(
    app: &App,
    pending: &mut Vec<Effect>,
    audio_tx: &Sender<AudioCmd>,
    api_tx: &Sender<ApiCmd>,
    event_tx: &Sender<Event>,
) {
    for effect in pending.drain(..) {
        match effect {
            Effect::Audio(cmd) => {
                // A send with nobody listening means the audio thread died
                // un-caught. Say so through the ordinary event path — the
                // silent discard here was every later keypress vanishing
                // with no word as to why (audit #32).
                if audio_tx.send(cmd).is_err() {
                    let _ = event_tx.send(Event::AudioFailed("the audio thread is gone".into()));
                }
            }
            Effect::Api(cmd) => {
                // A server that presents its own certificate needs the
                // STREAM client to extend the same trust the api client is
                // about to — the flag rides the command either way, and
                // this is the one native funnel both front ends share.
                if let ApiCmd::Connect { server, self_signed: true, .. }
                | ApiCmd::Login { server, self_signed: true, .. } = &cmd
                {
                    crate::engine::http::trust_server(server);
                }
                let _ = api_tx.send(cmd);
            }
            Effect::Discover => worker::spawn_discovery(event_tx.clone()),
            // A queued track's server that presents its own certificate:
            // the stream client extends the trust the entry opted into.
            Effect::Trust(server) => crate::engine::http::trust_server(&server),
            // A parent's peer list folds into the saved servers; nothing is
            // written when nothing changed (contract clauses 20–23).
            Effect::SavePeers { parent, listed } => {
                // The peers of one that is not listed could be neither
                // opened nor removed.
                if let Ok(mut config) = config::load()
                    && !stays_off(app, &config, &parent)
                    && config::reconcile_peers(&mut config, &parent, &listed)
                    && let Err(e) = config::save(&config)
                {
                    eprintln!("warning: could not save the peer list: {e}");
                }
            }
            // A server entry's Auto DJ library rules (auto-dj contract,
            // clause 51).
            Effect::SaveDjLibrary { server, overrides } => {
                if let Err(e) = config::save_dj_library(&server, &overrides) {
                    eprintln!("warning: could not save the Auto DJ sources: {e}");
                }
            }
            Effect::SaveSession => {
                // A read-only config directory shouldn't take the app down;
                // the sign-in just won't survive to the next run.
                if let Err(e) = save_login(app) {
                    eprintln!("warning: could not save sign-in: {e}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::types::{Track, TrackMetadata};

    fn mouse_at(kind: MouseEventKind, column: u16, row: u16) -> event::MouseEvent {
        event::MouseEvent {
            kind,
            column,
            row,
            modifiers: ratatui::crossterm::event::KeyModifiers::NONE,
        }
    }

    /// `cargo test the_panic_hook -- --ignored` — swaps the process-global
    /// panic hook, so it must run alone, not beside parallel tests.
    /// (The cleanup bytes go to the real stdout: a mouse-off and a
    /// title-pop, both no-ops on a terminal that never turned them on.)
    #[test]
    #[ignore = "swaps the process-global panic hook; run alone"]
    fn the_panic_hook_cleans_up_then_hands_over_except_where_panics_are_caught() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let base_ran = Arc::new(AtomicUsize::new(0));
        let counting = base_ran.clone();
        let original = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |_| {
            counting.fetch_add(1, Ordering::SeqCst);
        }));
        install_panic_hook();

        // An ordinary thread's panic runs the cleanup and reaches the
        // hook that was installed before ours — ratatui's, in real life.
        let _ = std::thread::Builder::new()
            .name("smoke-ordinary".into())
            .spawn(|| panic!("ordinary"))
            .unwrap()
            .join();
        assert_eq!(base_ran.load(Ordering::SeqCst), 1, "chained through to the previous hook");

        // The audio thread's panic is caught downstream and reported as
        // AudioFailed; the hook must not "recover" a terminal that is
        // still being drawn, so nothing runs — ratatui's restore included.
        let _ = std::thread::Builder::new()
            .name(worker::AUDIO_THREAD.into())
            .spawn(|| panic!("caught elsewhere"))
            .unwrap()
            .join();
        assert_eq!(base_ran.load(Ordering::SeqCst), 1, "stood back for the audio thread");

        let _ = std::panic::take_hook();
        std::panic::set_hook(original);
    }

    /// The requests that keep the loop brisk (performance audit #82): the
    /// server's answers and a transport change's first status — never a
    /// volume nudge or a save, which nobody waits on.
    #[test]
    fn a_request_the_screen_waits_on_keeps_the_loop_brisk() {
        let play = Effect::Audio(AudioCmd::Play { url: "http://x/a.mp3".into(), duration_hint: None });
        assert!(awaits_answer(&play));
        assert!(awaits_answer(&Effect::Audio(AudioCmd::Seek(12.0))));
        assert!(awaits_answer(&Effect::Api(ApiCmd::Shutdown)));
        assert!(awaits_answer(&Effect::Discover));
        assert!(!awaits_answer(&Effect::Audio(AudioCmd::SetVolume(0.5))));
        assert!(!awaits_answer(&Effect::SaveSession));
        assert!(!awaits_answer(&Effect::Trust("http://x".into())));
    }

    #[test]
    fn a_sweep_of_pointer_moves_collapses_to_where_it_ended() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let moved = |x, y| TermEvent::Mouse(mouse_at(MouseEventKind::Moved, x, y));
        let click = TermEvent::Mouse(mouse_at(MouseEventKind::Down(MouseButton::Left), 5, 5));
        let key = TermEvent::Key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));

        // Two sweeps around a click and a key: each sweep keeps only its
        // final position, and nothing changes order or goes missing.
        let inputs = vec![
            moved(1, 1),
            moved(2, 1),
            moved(3, 1),
            click.clone(),
            moved(4, 2),
            moved(9, 9),
            key.clone(),
        ];
        assert_eq!(collapse_moves(inputs), vec![moved(3, 1), click, moved(9, 9), key]);
    }

    #[test]
    fn a_click_on_either_row_of_a_mirrored_bar_seeks() {
        // On a tall terminal the bar is two rows — the shape and the
        // scrubber — and the whole band is the control. The handler takes
        // the column and asks `contains` about the row, so the extra row
        // costs it nothing and buys a bigger target.
        let height = config::DEFAULT_MIRROR_MIN_HEIGHT + 4;
        let area = Rect { x: 0, y: 0, width: 80, height };
        let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
        app.connected = true;
        app.status.duration = 300.0;
        app.status.source = "http://host/a.mp3".into();

        let bar = ui::progress_area(&app, area);
        for row in bar.y..bar.y + bar.height {
            let effects = on_mouse(
                &mut app,
                mouse_at(MouseEventKind::Down(MouseButton::Left), bar.x, row),
                area,
            );
            assert_eq!(
                effects,
                vec![Effect::Audio(AudioCmd::Seek(0.0))],
                "row {row} of the band is the same control"
            );
        }

        // And the row above the band is the track's name, which is not.
        let effects = on_mouse(
            &mut app,
            mouse_at(MouseEventKind::Down(MouseButton::Left), bar.x, bar.y - 1),
            area,
        );
        assert!(effects.is_empty(), "the name is not a scrubber");
    }

    #[test]
    fn a_click_on_the_bar_seeks_and_nothing_else_does_anything() {
        let area = Rect { x: 0, y: 0, width: 80, height: 24 };
        let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
        app.connected = true;
        app.files.set(
            ["A", "B", "C", "D", "E", "F"]
                .iter()
                .map(|label| app::Entry::Dir { label: (*label).into(), path: (*label).into() })
                .collect(),
        );
        app.status.duration = 300.0;
        app.status.source = "http://host/a.mp3".into();

        // A click on the bar seeks to where it was clicked.
        let bar = ui::progress_area(&app, area);
        let effects = on_mouse(
            &mut app,
            mouse_at(MouseEventKind::Down(MouseButton::Left), bar.x, bar.y),
            area,
        );
        assert_eq!(effects, vec![Effect::Audio(AudioCmd::Seek(0.0))], "the left edge is the start");

        let effects = on_mouse(
            &mut app,
            mouse_at(MouseEventKind::Down(MouseButton::Left), bar.x + 20, bar.y),
            area,
        );
        let Some(Effect::Audio(AudioCmd::Seek(to))) = effects.first() else {
            panic!("expected a seek, got {effects:?}");
        };
        assert!(*to > 60.0 && *to < 120.0, "a fifth or so of the way in: {to}");

        // A click anywhere else is not a seek, and nor is one on the clock.
        let body = ui::regions(area).body;
        for (column, row) in [(4, body.y + 2), (4, 0), (bar.right() - 2, bar.y)] {
            let kind = MouseEventKind::Down(MouseButton::Left);
            assert!(
                on_mouse(&mut app, mouse_at(kind, column, row), area).is_empty(),
                "({column}, {row}) should not seek"
            );
        }

        // Moving the pointer about is not an event worth an effect.
        assert!(on_mouse(&mut app, mouse_at(MouseEventKind::Moved, 10, 10), area).is_empty());
    }

    #[test]
    fn in_apple_terminal_a_click_on_the_bar_seeks_once() {
        let area = Rect { x: 0, y: 0, width: 80, height: 24 };
        let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
        app.connected = true;
        app.status.duration = 300.0;
        app.status.source = "http://host/a.mp3".into();
        let bar = ui::progress_area(&app, area);
        // Apple Terminal's click: the instant pair, then the same again at
        // the physical release (the kit's EchoFilter).
        let click = [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)];
        let seeks = |app: &mut App, echo: &mut crate::kit::EchoFilter| -> usize {
            click
                .iter()
                .chain(click.iter())
                .map(|kind| take_mouse(app, echo, mouse_at(*kind, bar.x + 20, bar.y), area).len())
                .sum()
        };
        assert_eq!(seeks(&mut app, &mut crate::kit::EchoFilter::new(true)), 1, "the echo seeks nothing");
        // Every other terminal's events are left as they come: there, the
        // same events are two clicks.
        assert_eq!(seeks(&mut app, &mut crate::kit::EchoFilter::new(false)), 2);
    }

    #[test]
    fn the_queue_saver_writes_the_snapshot_and_removes_it_when_cleared_or_off() {
        let _scratch = crate::config::testing::Scratch::new("queue-saver");
        let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
        app.connected = true;
        app.push_queue(Track { filepath: "music/a.mp3".into(), metadata: Default::default() });
        app.push_queue(Track { filepath: "music/b.mp3".into(), metadata: Default::default() });
        app.queue.current = Some(1);
        app.status = crate::player::PlayerStatus {
            playing: true,
            position: 9.0,
            source: "http://host:3000/media/music/b.mp3?token=tok".into(),
            ..Default::default()
        };

        let mut saver = QueueSaver::new(&app);
        saver.flush(&app);
        let saved = load_queue_snapshot().expect("the snapshot is on disk");
        assert_eq!(saved.items.len(), 2);
        assert_eq!((saved.index, saved.position), (Some(1), 9.0));
        assert_eq!(saved.items[1].origin.server, "http://host:3000");

        // A tick with nothing changed writes nothing new; a change is
        // written once the debounce has passed (forced here by flushing).
        app.queue.clear();
        app.status = Default::default();
        saver.flush(&app);
        assert!(load_queue_snapshot().is_none(), "a cleared queue takes the file with it");

        // Off: the file goes and stays gone.
        app.push_queue(Track { filepath: "music/c.mp3".into(), metadata: Default::default() });
        saver.flush(&app);
        assert!(load_queue_snapshot().is_some());
        app.resume_queue = false;
        saver.tick(&app);
        assert!(load_queue_snapshot().is_none(), "the setting off drops the snapshot");
        saver.flush(&app);
        assert!(load_queue_snapshot().is_none(), "and nothing is written while it is off");

        // And startup brings a saved queue back only while the setting is on.
        app.resume_queue = true;
        let mut saver = QueueSaver::new(&app);
        saver.flush(&app);
        let start = startup(None, None, None);
        assert!(start.queue.is_some(), "the default setting is on");
    }

    #[test]
    fn the_checkpoint_writes_the_place_and_leaves_the_rows_alone() {
        // Performance audit #106: while nothing about the rows changes, the
        // ten-second checkpoint rewrites a few dozen bytes naming them —
        // and a relaunch still comes back at the checkpointed second.
        let _scratch = crate::config::testing::Scratch::new("queue-place");
        let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
        app.connected = true;
        for name in ["a", "b", "c"] {
            app.push_queue(Track { filepath: format!("music/{name}.mp3"), metadata: Default::default() });
        }
        app.queue.current = Some(1);
        app.status = crate::player::PlayerStatus {
            playing: true,
            position: 9.0,
            source: "http://host:3000/media/music/b.mp3?token=tok".into(),
            ..Default::default()
        };
        let mut saver = QueueSaver::new(&app);
        let ten_seconds_on = |saver: &mut QueueSaver| {
            saver.last_write -= QueueSaver::CHECKPOINT;
        };

        // The first checkpoint of a launch writes the rows: the file the
        // last launch left is not what this one restored.
        ten_seconds_on(&mut saver);
        saver.tick(&app);
        let rows = config::load_queue_file().unwrap().expect("the rows are written");
        assert!(config::load_queue_place_file().unwrap().is_none());

        // Later checkpoints write the place alone.
        app.status.position = 31.5;
        ten_seconds_on(&mut saver);
        saver.tick(&app);
        assert_eq!(config::load_queue_file().unwrap().unwrap(), rows, "the rows untouched, byte for byte");
        let place = config::load_queue_place_file().unwrap().expect("the place is written");
        assert!(place.len() < 100, "{place}");
        let back = load_queue_snapshot().unwrap();
        assert_eq!((back.index, back.position), (Some(1), 31.5), "a relaunch comes back at the checkpoint");
        assert_eq!(back.items.len(), 3);

        // Paused, nothing is written at all.
        app.status.paused = true;
        app.status.position = 40.0;
        ten_seconds_on(&mut saver);
        saver.tick(&app);
        assert_eq!(load_queue_snapshot().unwrap().position, 31.5);
        app.status.paused = false;

        // An edit writes the rows again under a new stamp, which the old
        // place no longer names: the rows' own place stands.
        app.status.position = 50.0;
        app.queue.move_row(2, 0);
        saver.tick(&app);
        saver.dirty_since = saver.dirty_since.map(|since| since - QueueSaver::DEBOUNCE);
        saver.tick(&app);
        assert_ne!(config::load_queue_file().unwrap().unwrap(), rows);
        assert_eq!(config::load_queue_place_file().unwrap().unwrap(), place, "the stale place is still there");
        let back = load_queue_snapshot().unwrap();
        assert_eq!((back.index, back.position), (Some(2), 50.0), "and is not taken");

        // A tag learned in place is a change to the rows too.
        let written = config::load_queue_file().unwrap().unwrap();
        let origin = app.queue.items[0].origin.clone();
        assert!(!app.rate_track(&origin, "music/b.mp3", Some(8)).is_empty());
        saver.tick(&app);
        assert!(saver.dirty_since.is_some(), "the rating is waiting for the debounce");
        saver.flush(&app);
        assert_ne!(config::load_queue_file().unwrap().unwrap(), written);

        // Cleared, both files go.
        app.queue.clear();
        app.status = Default::default();
        ten_seconds_on(&mut saver);
        saver.checkpoint(&app);
        saver.flush(&app);
        assert!(config::load_queue_file().unwrap().is_none());
        assert!(config::load_queue_place_file().unwrap().is_none(), "the place goes with its rows");
    }

    #[test]
    fn rows_gone_from_the_drive_are_written_whole_again() {
        // The review of performance audit #106: a checkpoint's place names
        // the rows this saver wrote last. The setting turned off takes them
        // away, and so can another copy of the player, or a hand. Turned
        // back on, or finding them gone or replaced, the saver writes the
        // rows whole — never a place naming rows that are not there.
        let _scratch = crate::config::testing::Scratch::new("queue-rows-gone");
        let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
        app.connected = true;
        for name in ["a", "b", "c"] {
            app.push_queue(Track { filepath: format!("music/{name}.mp3"), metadata: Default::default() });
        }
        app.queue.current = Some(1);
        app.status = crate::player::PlayerStatus {
            playing: true,
            position: 9.0,
            source: "http://host:3000/media/music/b.mp3?token=tok".into(),
            ..Default::default()
        };
        let mut saver = QueueSaver::new(&app);
        let ten_seconds_on = |saver: &mut QueueSaver, app: &App| {
            saver.last_write -= QueueSaver::CHECKPOINT;
            saver.tick(app);
        };
        let saved = || load_queue_snapshot().map(|s| (s.items.len(), s.index, s.position));
        ten_seconds_on(&mut saver, &app);
        app.status.position = 20.0;
        ten_seconds_on(&mut saver, &app);
        assert!(config::load_queue_place_file().unwrap().is_some(), "checkpointing by the place");

        // Off, and both files go; on again, and the rows are owed at once,
        // playing or not — then written whole.
        app.resume_queue = false;
        saver.tick(&app);
        assert!(config::load_queue_file().unwrap().is_none());
        assert!(config::load_queue_place_file().unwrap().is_none());
        app.resume_queue = true;
        app.status.paused = true;
        saver.tick(&app);
        assert!(saver.dirty_since.is_some(), "the rows wait only for the debounce");
        saver.dirty_since = saver.dirty_since.map(|since| since - QueueSaver::DEBOUNCE);
        saver.tick(&app);
        assert_eq!(saved(), Some((3, Some(1), 20.0)), "the queue is on the drive again");

        // And a checkpoint that comes first writes the rows, not a place.
        app.status.paused = false;
        app.resume_queue = false;
        saver.tick(&app);
        app.resume_queue = true;
        app.status.position = 25.0;
        saver.checkpoint(&app);
        assert_eq!(saved(), Some((3, Some(1), 25.0)), "off and on, the checkpoint writes the rows");
        saver.tick(&app);
        saver.dirty_since = saver.dirty_since.map(|since| since - QueueSaver::DEBOUNCE);
        saver.tick(&app);

        // Taken by someone else: the next checkpoint puts them back.
        std::fs::remove_file(config::queue_path().unwrap()).unwrap();
        app.status.position = 35.0;
        ten_seconds_on(&mut saver, &app);
        assert_eq!(saved(), Some((3, Some(1), 35.0)), "a deleted file is written again");

        // Replaced by someone else: the same — the place alone would name
        // rows that are not the ones there.
        config::save_queue_file("{}").unwrap();
        app.status.position = 45.0;
        ten_seconds_on(&mut saver, &app);
        assert_eq!(saved(), Some((3, Some(1), 45.0)), "a replaced file is written again");

        // Left as this saver wrote it, the checkpoint is the place again.
        let rows = config::load_queue_file().unwrap().unwrap();
        app.status.position = 55.0;
        ten_seconds_on(&mut saver, &app);
        assert_eq!(config::load_queue_file().unwrap().unwrap(), rows, "the rows untouched");
        assert_eq!(saved(), Some((3, Some(1), 55.0)));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "without Queue::touch")]
    fn a_debug_build_catches_rows_changed_behind_the_revisions_back() {
        // Performance audit #108: the saver trusts the revision; a writer
        // of the public rows that forgets to move it is caught here, not
        // discovered as a queue that silently stopped being saved.
        let _scratch = crate::config::testing::Scratch::new("queue-rev");
        let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
        app.push_queue(Track { filepath: "music/a.mp3".into(), metadata: Default::default() });
        let mut saver = QueueSaver::new(&app);
        saver.tick(&app);
        app.queue.items[0].track.filepath = "music/b.mp3".into();
        saver.tick(&app);
    }

    #[test]
    fn a_paused_session_is_checkpointed_once_and_then_left_be() {
        // Performance audit #107: stats.json is written every ten seconds
        // while the session's listening moves; a pause is written once —
        // the time listened up to it, the pause counted — and then nothing
        // until something a recovery would read changes again.
        let _scratch = crate::config::testing::Scratch::new("stats-pause");
        let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
        app.connected = true;
        app.capabilities.stats = true;
        app.push_queue(Track { filepath: "music/a.mp3".into(), metadata: Default::default() });
        let effects = app.handle_action(crate::tui::app::Action::PlayPause);
        let url = effects
            .iter()
            .find_map(|e| match e {
                crate::tui::app::Effect::Audio(crate::tui::worker::AudioCmd::Play { url, .. }) => Some(url.clone()),
                _ => None,
            })
            .expect("a play");
        let status = |position: f64, paused: bool| {
            crate::tui::worker::Event::Status(crate::player::PlayerStatus {
                playing: true,
                paused,
                position,
                duration: 200.0,
                volume: 1.0,
                source: url.clone(),
            })
        };
        let mut saver = QueueSaver::new(&app);
        // Ten seconds on: the file's text when the checkpoint wrote it (the
        // old one is taken away first, so any write at all shows).
        let ten_seconds = |saver: &mut QueueSaver, app: &App| {
            saver.stats_last_write -= QueueSaver::CHECKPOINT;
            config::delete_stats_file().unwrap();
            saver.tick_stats(app, std::time::Instant::now());
            config::load_stats_file().unwrap()
        };
        let session = |text: Option<String>| {
            let snapshot: crate::tui::app::stats::StatsSnapshot = serde_json::from_str(&text.expect("written")).unwrap();
            let s = snapshot.inflight.expect("the open session");
            (s.played_ms, s.pause_count, s.paused)
        };
        for p in 0..=4 {
            app.apply_event(status(f64::from(p), false));
        }
        assert_eq!(session(ten_seconds(&mut saver, &app)), (4000, 0, false), "playing: checkpointed");
        for p in 5..=6 {
            app.apply_event(status(f64::from(p), false));
        }
        app.apply_event(status(6.0, true));
        assert_eq!(session(ten_seconds(&mut saver, &app)), (6000, 1, true), "the pause, written once");
        for _ in 0..30 {
            assert!(ten_seconds(&mut saver, &app).is_none(), "five minutes paused: nothing new, nothing written");
        }

        // A seek while paused moves the furthest point, which decides a
        // completion: written. Then playing again writes as before.
        app.apply_event(status(150.0, true));
        assert!(ten_seconds(&mut saver, &app).is_some());
        app.apply_event(status(150.0, false));
        app.apply_event(status(151.0, false));
        assert_eq!(session(ten_seconds(&mut saver, &app)), (7000, 1, false));
    }

    #[test]
    fn a_paused_checkpoint_that_did_not_land_is_tried_again() {
        // The review of #107: only a write that landed counts as the
        // session's progress on the drive. A pause whose write failed is
        // written at a later checkpoint, not left for the next play.
        let _scratch = crate::config::testing::Scratch::new("stats-retry");
        let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
        app.connected = true;
        app.capabilities.stats = true;
        app.push_queue(Track { filepath: "music/a.mp3".into(), metadata: Default::default() });
        let effects = app.handle_action(crate::tui::app::Action::PlayPause);
        let Some(crate::tui::app::Effect::Audio(crate::tui::worker::AudioCmd::Play { url, .. })) =
            effects.iter().find(|e| matches!(e, crate::tui::app::Effect::Audio(crate::tui::worker::AudioCmd::Play { .. })))
        else {
            panic!("a play: {effects:?}");
        };
        let status = |position: f64, paused: bool| {
            crate::tui::worker::Event::Status(crate::player::PlayerStatus {
                playing: true,
                paused,
                position,
                duration: 200.0,
                volume: 1.0,
                source: url.clone(),
            })
        };
        let mut saver = QueueSaver::new(&app);
        let ten_seconds = |saver: &mut QueueSaver, app: &App| {
            saver.stats_last_write -= QueueSaver::CHECKPOINT;
            saver.tick_stats(app, std::time::Instant::now());
        };
        for p in 0..=4 {
            app.apply_event(status(f64::from(p), false));
        }
        app.apply_event(status(4.0, true));

        // A directory where the file goes: the rename over it fails.
        let path = config::stats_path().unwrap();
        std::fs::create_dir_all(&path).unwrap();
        ten_seconds(&mut saver, &app);
        assert!(path.is_dir(), "the write did not land");
        std::fs::remove_dir(&path).unwrap();
        ten_seconds(&mut saver, &app);
        let text = config::load_stats_file().unwrap().expect("tried again, and written");
        let snapshot: crate::tui::app::stats::StatsSnapshot = serde_json::from_str(&text).unwrap();
        let s = snapshot.inflight.expect("the open session");
        assert_eq!((s.played_ms, s.pause_count, s.paused), (4000, 1, true));
        config::delete_stats_file().unwrap();
        ten_seconds(&mut saver, &app);
        assert!(config::load_stats_file().unwrap().is_none(), "and once it lands, left be");
    }

    #[test]
    fn a_shell_with_the_seeds_sheet_loads_what_stay_close_kept_and_one_without_the_pins() {
        // The file desktop Stay close saved (auto-dj decision 41): a pin and
        // an unpinned row it showed.
        let row = |path: &str, pinned: bool| config::SeedPrefs {
            server: "http://host:3000".into(),
            path: path.into(),
            pinned,
            ..Default::default()
        };
        let mut prefs = config::PlayerPrefs::default();
        prefs.dj.sonic_anchor = "locked".into();
        prefs.dj.more_like_pins = vec![row("p", true), row("b", false)];
        let paths = |app: &App| app.seeds.more_like.iter().map(|s| s.key.path.clone()).collect::<Vec<_>>();

        let sheet = app_for(test_startup(prefs.clone()), true);
        assert!(sheet.dj_shows_seeds, "set before the prefs were read");
        assert!(sheet.seeds.frozen());
        assert_eq!(paths(&sheet), ["p", "b"], "every row Stay close kept");

        let tui = app_from(test_startup(prefs));
        assert!(!tui.dj_shows_seeds);
        assert!(tui.seeds.frozen(), "still Stay close");
        assert_eq!(paths(&tui), ["p"], "the TUI lets go of what desktop Stay close kept");
    }

    #[test]
    fn the_bundled_server_is_seeded_once_as_the_default() {
        let _scratch = crate::config::testing::Scratch::new("bundled-seed");
        // First boot: no servers saved. The bundled one is created without
        // credentials and made the default (contract clause 51), and the
        // session opens on it.
        let start = startup(None, None, Some("nas.local:3000".into()));
        assert_eq!(start.bundled.as_deref(), Some("http://nas.local:3000"));
        assert_eq!(start.server.as_deref(), Some("http://nas.local:3000"));
        let config = config::load().unwrap();
        assert_eq!(config.servers.len(), 1);
        assert_eq!(config.default_server.as_deref(), Some("http://nas.local:3000"));
        assert!(config.servers[0].username.is_none(), "no credentials seeded");

        // The user later chose another default: the next boot leaves that
        // standing, and the bundled entry is not seeded a second time.
        let mut config = config::load().unwrap();
        config::touch_server(&mut config, "http://office.local:3000", None);
        config::set_default_server(&mut config, Some("http://office.local:3000"));
        config::save(&config).unwrap();
        let start = startup(None, None, Some("http://nas.local:3000".into()));
        assert_eq!(start.server.as_deref(), Some("http://office.local:3000"), "the chosen default stands");
        assert_eq!(start.bundled.as_deref(), Some("http://nas.local:3000"), "still guarded");
        assert_eq!(config::load().unwrap().servers.len(), 2, "seeded once, not twice");

        // Without the flag the same config boots as it always did: nothing
        // about the mode persists.
        let start = startup(None, None, None);
        assert!(start.bundled.is_none());
    }

    /// A pairing code is the one way to its server, and an admin's to hand
    /// out. A session saved with none in hand took away the one that was
    /// saved; and a parent's, which had been pasted with its peer as the
    /// session, was not saved at all.
    #[test]
    fn a_pairing_code_is_saved_with_its_server_and_never_taken_away() {
        let scratch = crate::config::testing::Scratch::new("save-pairing");
        let _ = &scratch;
        let [(code, barn), (_, far)] = [1, 2].map(crate::quickconnect::testing::code_for);
        let peer = config::peer_identity(&barn, 7);
        let save = |id: &str, code: Option<&String>| {
            let mut app = App::new(None, Some("jwt".into()), Some("paul".into()));
            app.session.peer = config::peer_identity_parts(id).map(|(row, parent)| (parent.to_string(), row));
            app.session.server_id = id.into();
            app.session.tunnel_code = code.cloned();
            save_login(&app).unwrap();
            let credentials = config::load_credentials().unwrap();
            let servers = config::load().unwrap().servers.into_iter().map(|s| s.url).collect::<Vec<_>>();
            (servers, config::pairing_for(&credentials, &barn), config::token_for(&credentials, &far))
        };
        let kept = || (vec![barn.clone()], Some(code.clone()), None);
        assert_eq!(save(&peer, Some(&code)), kept(), "under the parent it leads to");
        assert_eq!(save(&barn, None), kept());
        assert_eq!(save(&peer, None), kept());
        assert_eq!(save(&far, None), kept(), "one with no way to it is not listed");
    }

    #[test]
    fn a_config_that_would_not_load_is_left_alone_rather_than_replaced() {
        let scratch = crate::config::testing::Scratch::new("remember-broken");
        let path = config::config_path().unwrap();
        // A typo in a file the docs invite you to edit. Startup runs on
        // defaults after this, so the danger is quitting: `remember` used to
        // save those defaults back and take the servers and keys with them.
        let broken = "[theme\naccent = \"cyan\"\n\n[[server]]\nurl = \"http://host:3000\"\n";
        std::fs::write(&path, broken).unwrap();

        let mut app = App::new(Some("http://host:3000".into()), None, Some("alice".into()));
        app.session.server_id = "http://host:3000".into();
        app.path = "music/Artist".into();
        remember(&app);

        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            broken,
            "the file is the user's to fix, byte for byte"
        );
        assert!(scratch.dir.join("config.tmp").symlink_metadata().is_err(), "and no temp left");

        // A config that *does* load is still written, or this would prove
        // nothing but that saving is broken.
        std::fs::write(&path, "version = 1\n").unwrap();
        remember(&app);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("music/Artist"), "got: {saved}");
    }

    /// A server taken off the list was put back as the player closed, for the
    /// session was still on it: first in the list, so the next launch opened
    /// it, and without its token. A peer's name on its own opened nothing.
    #[test]
    fn a_server_taken_off_the_list_stays_off_it_as_its_place_is_kept() {
        let scratch = crate::config::testing::Scratch::new("remember-unlisted");
        let _ = &scratch;
        let (attic, office) = ("http://attic:3000", "http://office:3000");
        let listed_after = |id: &str, unlisted: &[&str]| {
            let config = config::Config { servers: vec![config::ServerEntry { url: office.into(), ..Default::default() }], ..Default::default() };
            config::save(&config).unwrap();
            let mut app = App::new(None, None, None);
            app.session.server_id = id.into();
            app.unlisted = unlisted.iter().map(|gone| gone.to_string()).collect();
            remember(&app);
            config::load().unwrap().servers.into_iter().map(|s| s.url).collect::<Vec<_>>()
        };
        assert_eq!(listed_after(attic, &[]), [attic, office], "one given on the command line is saved");
        assert_eq!(listed_after(attic, &[attic]), [office]);
        assert_eq!(listed_after(&config::peer_identity(attic, 7), &[attic]), [office]);
        assert_eq!(listed_after(office, &[office]), [office], "added again since");
    }

    /// One taken off the list while it was still being reached, or signed in
    /// to again since, was put back by its answer: first in the list, with its
    /// token and its pairing code, and the servers connected to it.
    #[test]
    fn a_server_taken_off_the_list_stays_off_it_whatever_it_answers() {
        let scratch = crate::config::testing::Scratch::new("save-unlisted");
        let _ = &scratch;
        let (code, barn) = crate::quickconnect::testing::code_for(1);
        let after = |id: &str, coded: bool, unlisted: &[&str]| {
            config::save(&config::Config::default()).unwrap();
            config::save_credentials(&config::Credentials::default()).unwrap();
            let mut app = App::new(None, Some("jwt".into()), Some("paul".into()));
            app.session.server_id = id.into();
            app.session.tunnel_code = coded.then(|| code.clone());
            app.unlisted = unlisted.iter().map(|gone| gone.to_string()).collect();
            let ((audio, _a), (api, _b), (events, _c)) =
                (std::sync::mpsc::channel(), std::sync::mpsc::channel(), std::sync::mpsc::channel());
            let mut pending = vec![Effect::SaveSession, Effect::SavePeers { parent: id.into(), listed: vec![(7, "Shed".into())] }];
            dispatch(&app, &mut pending, &audio, &api, &events);
            let credentials = config::load_credentials().unwrap();
            (config::load().unwrap().servers.len(), credentials.tokens.len(), credentials.pairings.len())
        };
        assert_eq!(after("http://attic:3000", false, &[]), (2, 1, 0), "a server and its peer");
        assert_eq!(after("http://attic:3000", false, &["http://attic:3000/"]), (0, 0, 0));
        assert_eq!(after(&barn, true, &["http://attic:3000"]), (2, 1, 1));
        assert_eq!(after(&barn, true, &[&barn]), (0, 0, 0));
        // One that opened although its code was taken back.
        assert_eq!(after(&barn, false, &[]), (0, 0, 0));
    }

    #[test]
    fn the_window_title_says_what_is_playing_and_whether_it_stopped() {
        let mut app = App::new(Some("http://host:3000".into()), None, None);
        assert_eq!(window_title(&app), "mstream-player");

        app.now_playing = Some(Track {
            filepath: "lib/a.mp3".into(),
            metadata: TrackMetadata {
                title: Some("Moonlight".into()),
                artist: Some("Trio".into()),
                ..Default::default()
            },
        });
        assert_eq!(window_title(&app), "▶ Trio - Moonlight");

        // From outside the window a paused track and silence look identical,
        // so the title is the only place that can tell them apart.
        app.status.paused = true;
        assert_eq!(window_title(&app), "⏸ Trio - Moonlight");
    }
}
