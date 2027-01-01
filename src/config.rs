//! On-disk state, split by how much it matters if it leaks.
//!
//! Two files in the config directory:
//!
//! * `config.toml` — servers and preferences. Readable, diffable, safe to keep
//!   in a dotfiles repo, and fixable in an editor when something goes wrong.
//! * `credentials.toml` — access tokens, nothing else. Owner-only on unix, and
//!   the file you leave out of any sync.
//!
//! Both carry a schema version and are written by rename, so a crash or a full
//! disk leaves the previous file intact rather than a half-written one.
//!
//! This module also answers "where does scratch data go" ([`spool_dir`]) —
//! the settings live in config.toml, but the files themselves go under the
//! platform *cache* directory, which backup tools and tmpfs both treat
//! differently from config.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Bump when a change can't be read by older players. Adding optional fields
/// doesn't count — everything here is `#[serde(default)]`.
///
/// That promise is what makes [`Keep`] load-bearing: a newer player's file
/// passes this gate on an older binary, so the older binary has to write back
/// the settings it didn't understand rather than delete them.
pub const SCHEMA_VERSION: u32 = 1;

/// Whatever a file held that this build doesn't model.
///
/// Every table in these two files carries one. Without it, `save()` writes
/// only the fields this binary knows, so running an older player once — even
/// just starting and quitting it, which saves on exit — silently deletes the
/// newer player's settings. Two players sharing a config directory is the
/// ordinary case: a release and a build from source, or two machines syncing
/// the same dotfiles.
pub type Keep = toml::Table;

/// What a file with no `version` line is read as. The number exists to keep a
/// *newer* player's file from being misread; someone hand-writing a `[cache]`
/// section shouldn't have to know it, and refusing the whole file over the
/// missing line is the opposite of "fixable in an editor". Saving adds it.
fn current_version() -> u32 {
    SCHEMA_VERSION
}

const CONFIG_FILE: &str = "config.toml";
pub(crate) const CREDENTIALS_FILE: &str = "credentials.toml";
/// What Phase 3 wrote. Read once, then folded into the two files above.
const LEGACY_SESSION_FILE: &str = "session.json";

// ── Shapes ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "current_version")]
    pub version: u32,
    /// The server the player opens with, when set — outranking the
    /// most-recently-used order below. Holds the entry's identity (its URL,
    /// or a tunnel id); a value naming no saved server is ignored rather
    /// than repaired, so a hand-edit is never silently deleted.
    /// Top-level scalar, so it must serialize before the first table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_server: Option<String>,
    #[serde(default)]
    pub player: PlayerPrefs,
    #[serde(default, skip_serializing_if = "CachePrefs::is_unset")]
    pub cache: CachePrefs,
    /// `[log]` — how loud the debug log is, as the Settings tab left it.
    /// Absent means off; MSTREAM_LOG and RUST_LOG outrank it.
    #[serde(default, skip_serializing_if = "LogPrefs::is_unset")]
    pub log: LogPrefs,
    /// `[gui]` — the GUI player surface's own choices (`mstream-player gui`).
    #[serde(default, skip_serializing_if = "GuiPrefs::is_default")]
    pub gui: GuiPrefs,
    /// `[torrent]` — what a torrent handed to the GUI (`mstream-player gui
    /// --torrent …`) does on arrival.
    #[serde(default, skip_serializing_if = "TorrentPrefs::is_default")]
    pub torrent: TorrentPrefs,
    /// `[visualizer]` — the visualizer window's choices: the preset it
    /// opens on, the response curve, and each preset's knobs as its tuning
    /// panel left them.
    #[serde(default, skip_serializing_if = "VisualizerPrefs::is_default")]
    pub visualizer: VisualizerPrefs,
    /// Most recently used first, so the player knows where to reconnect
    /// without needing a timestamp or a "current" pointer.
    #[serde(default, rename = "server")]
    pub servers: Vec<ServerEntry>,
    /// Sections and keys this player does not read: a newer player's, and
    /// the `[keys]`, `[theme]`, `[display]` and `[mouse]` the terminal
    /// player before the GUI read, which an older release sharing the
    /// directory still does. Last so that what it holds is written after
    /// the fields above, which is also what TOML requires of anything that
    /// turns out to be a table.
    #[serde(flatten)]
    pub extra: Keep,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: SCHEMA_VERSION,
            default_server: None,
            player: PlayerPrefs::default(),
            cache: CachePrefs::default(),
            log: LogPrefs::default(),
            gui: GuiPrefs::default(),
            torrent: TorrentPrefs::default(),
            visualizer: VisualizerPrefs::default(),
            servers: Vec::new(),
            extra: Keep::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerPrefs {
    pub volume: f32,
    /// "off", "all" or "one".
    pub repeat: String,
    pub shuffle: bool,
    /// The server Auto DJ is armed FOR — a URL, a tunnel id or a peer
    /// identity — absent when it is off (auto-dj contract, clause 19).
    /// Remembered as on brings it back ARMED at launch, never playing
    /// (clause 61).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autodj_server: Option<String>,
    /// Play from's home: the server Start arms the DJ on, whichever one is
    /// browsed — the one chosen in the room's Play from, and whichever
    /// server the DJ last ran on. Absent until then (the session's own
    /// stands in).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autodj_home: Option<String>,
    /// The old mode — "off", "similar" or "tempo+key" — read once for the
    /// migration (a mode other than off arms the DJ on the remembered
    /// session's server) and never written again.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub autodj: String,
    /// Seconds of blend when one track ends and the next begins; 0 is off.
    /// Also adjustable live from the Settings tab (Phase C5).
    pub crossfade_seconds: f32,
    /// Sample-tight track boundaries when no crossfade is set. ON by
    /// default since C6: nothing of Phase C had shipped when the opt-in
    /// stance was written, the legacy serve contract keeps its own
    /// default, and albums playing as they were cut is the better first
    /// impression — the Settings tab turns it off in two keystrokes. The
    /// cost is one track of prefetch near each boundary.
    pub gapless: bool,
    /// Manual skips blend for a second instead of breathing (C6).
    pub blend_skips: bool,
    /// Pause and resume ride a short ramp instead of landing mid-wave (C6).
    pub pause_fade: bool,
    /// Save the play queue and your place, and restore them when the player
    /// reopens — paused at the spot, never auto-played (contract clauses
    /// 39–40). Off blocks the restore and drops the snapshot.
    pub resume_queue: bool,
    /// How Auto-DJ chooses, beyond the mode.
    pub dj: AutoDjPrefs,
    #[serde(flatten)]
    pub extra: Keep,
}

impl Default for PlayerPrefs {
    fn default() -> Self {
        PlayerPrefs {
            volume: 1.0,
            repeat: "off".to_string(),
            shuffle: false,
            autodj_server: None,
            autodj_home: None,
            autodj: String::new(),
            crossfade_seconds: 0.0,
            gapless: true,
            blend_skips: false,
            pause_fade: false,
            resume_queue: true,
            dj: AutoDjPrefs::default(),
            extra: Keep::new(),
        }
    }
}

impl PlayerPrefs {
    /// Take the settings a running player is holding, and keep the ones it
    /// never knew about.
    ///
    /// The app rebuilds these from its live state on the way out, so an
    /// assignment would put an empty [`Keep`] over the one that was loaded —
    /// preserving unknown keys through the read only to drop them at the
    /// write. Going through here is what makes the round trip complete.
    pub fn adopt(&mut self, fresh: PlayerPrefs) {
        let extra = std::mem::take(&mut self.extra);
        let dj_extra = std::mem::take(&mut self.dj.extra);
        *self = fresh;
        self.extra = extra;
        self.dj.extra = dj_extra;
    }
}

/// `[player.dj]` — Auto DJ's session-wide settings (auto-dj contract,
/// clause 51), plus the library rules that stand behind a server entry
/// that carries none of its own (`ServerEntry::dj_*`).
///
/// Kept as plain scalars and strings rather than enums so an unrecognised
/// value from a newer player degrades to the default instead of failing the
/// whole config load; the app parses each one leniently. The three legacy
/// keys are read for the migration and never written again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoDjPrefs {
    /// How many songs one turn asks for — random-songs' `limit`, 1–25.
    pub songs_per_fetch: u32,
    /// Sonic similarity: only songs that sound like the session.
    pub sonic: bool,
    /// The raw cosine floor the pool is drawn at, .30–.80.
    pub sonic_min_similarity: f64,
    /// "rolling" (Drift) or "locked" (Stay close): the seed lists' mode.
    pub sonic_anchor: String,
    /// What switching on with nothing queued does: "ask", "random", "pick".
    pub empty_queue: String,
    /// BPM continuity around the playing track.
    pub bpm: bool,
    /// ± BPM, 1–20; the wide set the server relaxes to is this plus two.
    pub bpm_tolerance: u32,
    /// Harmonic mixing on the session's Camelot anchor.
    pub harmonic: bool,
    /// How many recently-played artists to keep out of the next pick;
    /// zero is off. Kept from the player's own panel (decision 9).
    pub artist_cooldown: u32,
    /// The track-length window, in seconds; a bound on its rail (0 below,
    /// `length_ceiling` above) is not sent.
    pub length: bool,
    pub min_seconds: u32,
    pub max_seconds: u32,
    /// What "no maximum" was when the file was written: a day (86400)
    /// since the window took any length, and absent in a file from before,
    /// where it was the 20:00 end of a bar — so that file's `max_seconds =
    /// 1200` still reads as no maximum.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length_ceiling: Option<u32>,
    pub allow_unknown_length: bool,
    /// Smart filters — the mood filter every pick keeps to: a value per
    /// scale ("" is none), the tags, and how sure every group must be
    /// ("strict", "standard", "loose"). Nothing chosen is the filter off.
    pub mood_valence: String,
    pub mood_energy: String,
    pub mood_voice: String,
    pub mood_tags: Vec<String>,
    pub mood_level: String,
    /// The client-side keyword filter over title, artist, album, filepath.
    pub keyword_filter: bool,
    pub keywords: Vec<String>,
    /// Minimum rating, 1–10; zero means no floor. A server entry's own
    /// `dj_min_rating` overrides it.
    pub min_rating: u32,
    /// The genre filter's switch, apart from its mode (the record's
    /// `autoDJGenreEnabled` beside `autoDJGenreMode`). Absent in a file from
    /// before it existed — there `genre_mode = "off"` was the switch off,
    /// and the migration reads it so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genre_filter: Option<bool>,
    /// "whitelist" (only these) or "blacklist" (anything but these), kept
    /// while the switch is off; a server entry's own `dj_genre_filter` /
    /// `dj_genre_mode` / `dj_genres` override.
    pub genre_mode: String,
    pub genres: Vec<String>,
    /// Which genre links the list matches: "tag", "model", or absent for
    /// both; a server entry's own `dj_genre_source` overrides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genre_source: Option<String>,
    /// Legacy (the three-mode panel): a percent, "off" / "compatible" /
    /// "strict", and the perceptual 1–100 slider. Read for the migration,
    /// dropped on the next write.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tempo_tolerance: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_matching: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sonic_tightness: Option<u32>,
    /// Learn from skips (auto-dj clause 23): a quick skip of a DJ pick
    /// joins Less like. Off by default.
    pub learn_from_skips: bool,
    /// The Seeds sheet's "Clear pins when the queue is cleared" (clause 66),
    /// off by default: at a new queue — a clear, or a play that replaces the
    /// queue (clause 12).
    pub clear_pins_on_queue_clear: bool,
    /// The seed rows the file keeps, newest first (clause 66): the user's
    /// pins — and, saved in Stay close by the GUI, every row the sheet
    /// shows, each with its pin (More like up to sixteen where Stay close's
    /// one song came in, decision 42) — read row by row: one that does not
    /// read is let go, never the file.
    #[serde(deserialize_with = "seed_rows", skip_serializing_if = "Vec::is_empty")]
    pub more_like_pins: Vec<SeedPrefs>,
    #[serde(deserialize_with = "seed_rows", skip_serializing_if = "Vec::is_empty")]
    pub less_like_pins: Vec<SeedPrefs>,
    #[serde(flatten)]
    pub extra: Keep,
}

/// One kept Auto DJ seed row as `[player.dj]` keeps it (auto-dj contract,
/// clause 66): its server (and a peer's row id there), its path in wire
/// form, what the Seeds sheet shows of it — and, for a row Stay close keeps
/// that the user did not pin, the flag and an unpinned skip's Drift time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SeedPrefs {
    pub server: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<i64>,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// The user pinned it. A row Stay close keeps that the user did not pin is
    /// `false`; absent reads as a pin, as every row of a file from before was.
    #[serde(skip_serializing_if = "is_true")]
    pub pinned: bool,
    /// An unpinned skip's Drift time when Stay close froze it, in ms (clause
    /// 66, decision 36): its 30 minutes resume from there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drift_ms: Option<u64>,
}

impl Default for SeedPrefs {
    fn default() -> Self {
        SeedPrefs {
            server: String::new(),
            peer: None,
            path: String::new(),
            title: None,
            artist: None,
            album: None,
            // A row is a pin unless it says otherwise — every row of a file
            // from before the flag was one.
            pinned: true,
            drift_ms: None,
        }
    }
}

/// A list of seed rows, read row by row: a row that does not read — or a
/// value that is no list at all — is let go, never the whole config.
fn seed_rows<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<SeedPrefs>, D::Error> {
    Ok(match toml::Value::deserialize(d) {
        Ok(toml::Value::Array(rows)) => rows.into_iter().filter_map(|row| row.try_into().ok()).collect(),
        _ => Vec::new(),
    })
}

impl Default for AutoDjPrefs {
    fn default() -> Self {
        AutoDjPrefs {
            songs_per_fetch: crate::dj::DEFAULT_SONGS_PER_FETCH,
            // On by default: it is what makes a DJ more than shuffle, and
            // safe because a failing pool degrades instead of stopping
            // (contract clauses 30 and 43).
            sonic: true,
            sonic_min_similarity: crate::dj::DEFAULT_SONIC_MIN_SIMILARITY,
            sonic_anchor: "rolling".to_string(),
            empty_queue: "ask".to_string(),
            bpm: false,
            bpm_tolerance: crate::dj::DEFAULT_BPM_TOLERANCE,
            harmonic: false,
            // A little variety by default; a session that repeats an artist
            // immediately reads as broken even when the pick was legitimate.
            artist_cooldown: 3,
            length: false,
            min_seconds: 0,
            max_seconds: crate::dj::LENGTH_RAIL_SECONDS,
            length_ceiling: None,
            allow_unknown_length: false,
            mood_valence: String::new(),
            mood_energy: String::new(),
            mood_voice: String::new(),
            mood_tags: Vec::new(),
            mood_level: "standard".to_string(),
            keyword_filter: false,
            keywords: Vec::new(),
            min_rating: 0,
            // The legacy spelling on purpose: with `genre_filter` absent, a
            // mode of "off" is what reads as the switch off (see
            // `dj::Settings::from_prefs`) — for a config with no key at all
            // as much as for a file from before the switch had one. A
            // player never writes "off" itself.
            genre_filter: None,
            genre_mode: "off".to_string(),
            genres: Vec::new(),
            genre_source: None,
            tempo_tolerance: None,
            key_matching: None,
            sonic_tightness: None,
            learn_from_skips: false,
            clear_pins_on_queue_clear: false,
            more_like_pins: Vec::new(),
            less_like_pins: Vec::new(),
            extra: Keep::new(),
        }
    }
}

/// A server entry's own Auto DJ library rules, as the App's book carries
/// them (contract clause 51): the libraries switched off, and the rating
/// floor and genre filter when set here rather than in `[player.dj]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DjLibraryOverrides {
    pub sources_off: Vec<String>,
    pub min_rating: Option<u32>,
    /// The genre filter's switch and mode, two fields; an entry from before
    /// the switch had its own said "off" in the mode.
    pub genre_filter: Option<bool>,
    pub genre_mode: Option<String>,
    pub genres: Option<Vec<String>>,
    /// "tag", "model" or "both" when the entry chose a kind of its own.
    pub genre_source: Option<String>,
}

/// A server entry's Add from YouTube choices as one value: what the room
/// and the Files window start from, and what a Save writes back.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct YtdlPrefs {
    pub library: Option<String>,
    pub layout: Option<String>,
    pub layout_kind: Option<String>,
    pub format: Option<String>,
}

/// `[cache]` — where scratch data lives. Today that is only the streaming
/// spool (the playing track's buffer, one file at a time); a persistent
/// track cache would live under the same root if one ever grows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LogPrefs {
    /// Whether the debug log is written at all. Absent in configs from the
    /// one-field days, where a set `level` meant both switch and loudness —
    /// logging::init honours that reading when this key is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write: Option<bool>,
    /// "info", "debug" or "trace" — how loud, once writing at all.
    pub level: String,
    #[serde(flatten)]
    pub extra: Keep,
}

impl LogPrefs {
    pub fn is_unset(&self) -> bool {
        self.write.is_none() && self.level.is_empty() && self.extra.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CachePrefs {
    /// Cache root; spool files go in `spool/` inside it. Unset means the
    /// platform cache directory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
    #[serde(flatten)]
    pub extra: Keep,
}

impl CachePrefs {
    /// Keeps an empty `[cache]` header out of config.toml. A section holding
    /// only a newer player's keys is not empty — skipping it would delete
    /// them.
    fn is_unset(&self) -> bool {
        self.dir.is_none() && self.extra.is_empty()
    }
}

/// `[gui]`. The GUI player surface (`mstream-player gui`) keeps its own
/// choices here. (The bottom-bar choice lived here until 2026-08-29, when
/// the waveform bar was retired and the gold line became THE bar; a
/// leftover `bar` key rides `extra` harmlessly.)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiPrefs {
    /// Show the keyboard's names: the footer line of keys, and the
    /// ` — key` tail on a tooltip. Off by default — this surface is the
    /// pointer's.
    pub key_hints: bool,
    /// The Discover room's tab in front — `library` or `servers`
    /// (discovery-page contract, clause 40). The tab's old name `peers`
    /// reads as `servers`; `network`, or a word this build does not know,
    /// reads as no memory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discover_tab: Option<String>,
    /// The Discover room's window, in days — 7, 30, 90 or 0 for all time
    /// (clause 15). The server keeps nothing between calls (the contract's
    /// 2026-10-14 log), so the choice is remembered here; unset, or a
    /// number not among the four, asks the default 30.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discover_window: Option<u32>,
    /// The Genres room's kind — `tag`, `model` or `both` (mStream #716's
    /// `source`; library-rooms contract, clause 26). Unset, or a word this
    /// build does not know, reads as tags.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genre_source: Option<String>,
    #[serde(flatten)]
    pub extra: Keep,
}

impl GuiPrefs {
    fn is_default(&self) -> bool {
        *self == GuiPrefs::default()
    }
}

/// `[torrent]` — the Add-torrent room's one persisted choice: whether a
/// torrent that arrives from outside (the `--torrent` seam the installers'
/// file associations will launch) asks "add here, or hand it on?" first.
/// The arrival chooser's don't-ask-again box turns it off; the Settings
/// row is the way back (docs/ux-contracts/add-torrent.md, clause 51).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TorrentPrefs {
    pub ask: bool,
    #[serde(flatten)]
    pub extra: Keep,
}

impl Default for TorrentPrefs {
    fn default() -> Self {
        TorrentPrefs { ask: true, extra: Keep::new() }
    }
}

impl TorrentPrefs {
    fn is_default(&self) -> bool {
        *self == TorrentPrefs::default()
    }
}

/// `[visualizer]` — what the visualizer window's controls leave behind
/// (docs/ux-contracts/visualizer-window.md, clauses 9–15). Written by the
/// player, never by the window: the window reports what changed down its
/// stdout, and the player saves it the way every other setting is saved.
/// Unset is the calibrated default, so an untouched window writes nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualizerPrefs {
    /// The preset in front when the window last changed presets, by its
    /// file name — the name both apps number their presets by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// The response curve (`shader::audio::Curve`), one value at a time:
    /// the dB mapped to silence, the dB mapped to full, and the smoothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_db: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_db: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smoothing: Option<f32>,
    /// `[visualizer.knobs."<file>"]` — a preset's `// param:` knobs by name,
    /// only those turned away from the file's default. A name the preset no
    /// longer declares is ignored, not an error.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub knobs: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f32>>,
    #[serde(flatten)]
    pub extra: Keep,
}

impl VisualizerPrefs {
    fn is_default(&self) -> bool {
        *self == VisualizerPrefs::default()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ServerEntry {
    pub url: String,
    /// Who you sign in as. Not a secret — the token lives elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Where you were last browsing on this server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_path: Option<String>,
    /// Trust this server's own TLS certificate (self-signed, or an internal
    /// CA the OS doesn't know). Scoped to the one entry: every client built
    /// for this server skips verification, and no other server's does.
    #[serde(default, skip_serializing_if = "is_false")]
    pub self_signed: bool,
    /// A federated peer: reached through `peer.parent`, with no address,
    /// credentials or transport of its own (contract clauses 20–28). The
    /// entry's `url` is then the synthetic identity [`peer_identity`] mints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<PeerEntry>,
    /// Auto DJ's rules for this library (auto-dj contract, clause 51): the
    /// sources switched OFF, and — when set here rather than in
    /// `[player.dj]` — the rating floor and the genre filter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dj_sources_off: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dj_min_rating: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dj_genre_filter: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dj_genre_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dj_genres: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dj_genre_source: Option<String>,
    /// Add from YouTube's Where new songs land for this server: the
    /// library, the folders a song files into under it, and which of the
    /// presets that layout is — needed beside it, since "Same as Discover"
    /// and "Library layout" follow their source and must be told from a
    /// Custom layout that happens to read the same (`artistAlbum`,
    /// `artist`, `top`, `discover`, `library`, `custom`). A peer never
    /// carries them: the feature is the user's own server's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ytdl_library: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ytdl_layout: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ytdl_layout_kind: Option<String>,
    /// The format chosen last; read only while the server still takes it,
    /// and cleared when it refuses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ytdl_format: Option<String>,
    #[serde(flatten)]
    pub extra: Keep,
}

/// A federated peer as the config keeps it: another server's peer, reached
/// through that parent's browse and byte proxies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerEntry {
    /// The parent's identity — the saved entry it is reached through.
    pub parent: String,
    /// The peer's row id on that parent, which every proxy route keys on.
    pub id: i64,
    /// The peer's name as the parent reports it; a rename there is a new
    /// label, never a new identity.
    pub name: String,
    /// The parent stopped listing it: flagged, not deleted, since queued
    /// tracks point at it (contract clause 23). Forget drops the record.
    #[serde(default, skip_serializing_if = "is_false")]
    pub missing: bool,
    /// Parked by the user, and kept that way across every reconcile — a
    /// removal would only last until the parent's list was mirrored again
    /// (contract clause 24).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

/// Marks a saved peer's identity: `mstream+peer://<id>@<parent identity>`.
/// Not a scheme anything may dial — like the tunnel prefix, it names a
/// row, and the parent's address is inside it.
pub const PEER_ID_PREFIX: &str = "mstream+peer://";

pub fn peer_identity(parent: &str, id: i64) -> String {
    format!("{PEER_ID_PREFIX}{id}@{}", parent.trim_end_matches('/'))
}

/// A peer identity taken apart: the row id and the parent inside it.
pub fn peer_identity_parts(identity: &str) -> Option<(i64, &str)> {
    let (id, parent) = identity.strip_prefix(PEER_ID_PREFIX)?.split_once('@')?;
    Some((id.parse().ok()?, parent))
}

/// Whose account, token and trust serve `identity`: a peer's parent's, for a
/// peer has none of its own (contract clause 26), and any other's its own.
pub fn account_of(identity: &str) -> &str {
    peer_identity_parts(identity).map_or(identity, |(_, parent)| parent)
}

/// What `identity` becomes when the saved server `old` is re-addressed as
/// `new` (contract clause 1: the URL is the identity, so everything that
/// named it follows): the server itself, or a peer minted under it.
/// `None` for an identity the change does not touch.
pub fn renamed_identity(identity: &str, old: &str, new: &str) -> Option<String> {
    if same_server(identity, old) {
        return Some(new.to_string());
    }
    let (id, parent) = peer_identity_parts(identity)?;
    same_server(parent, old).then(|| peer_identity(new, id))
}

/// [`renamed_identity`] for what names its server the way a queued row does:
/// the server, or a peer's parent and the peer's number there.
pub fn renamed_row(server: &str, peer: Option<i64>, old: &str, new: &str) -> Option<(String, Option<i64>)> {
    let Some(id) = peer else {
        return renamed_identity(server, old, new).map(|server| (server, None));
    };
    let renamed = renamed_identity(&peer_identity(server, id), old, new)?;
    let (id, parent) = peer_identity_parts(&renamed)?;
    Some((parent.to_string(), Some(id)))
}

/// The saved server `old` was re-addressed as `new` — its entry already
/// carries the new spelling — and what named it follows (contract clause
/// 1): the default, the peers reached through it (their parent link and
/// the identity minted from it), Auto DJ's server. Both of the servers
/// room's edit paths call this; without it the peers said they had no
/// parent at the next switch. So does the parent's list, for a peer that
/// comes back under another number (clause 22).
pub fn follow_rename(config: &mut Config, old: &str, new: &str) {
    if let Some(server) = config.default_server.as_mut()
        && let Some(renamed) = renamed_identity(server, old, new)
    {
        *server = renamed;
    }
    for entry in config.servers.iter_mut() {
        if let Some(peer) = entry.peer.as_mut()
            && same_server(&peer.parent, old)
        {
            peer.parent = new.to_string();
            entry.url = peer_identity(new, peer.id);
        }
    }
    if let Some(server) = config.player.autodj_server.as_mut()
        && let Some(renamed) = renamed_identity(server, old, new)
    {
        *server = renamed;
    }
    if let Some(server) = config.player.autodj_home.as_mut()
        && let Some(renamed) = renamed_identity(server, old, new)
    {
        *server = renamed;
    }
    // Auto DJ's seed rows (auto-dj clause 66): a peer's row names its parent.
    let dj = &mut config.player.dj;
    for row in dj.more_like_pins.iter_mut().chain(dj.less_like_pins.iter_mut()) {
        if let Some((server, peer)) = renamed_row(&row.server, row.peer, old, new) {
            (row.server, row.peer) = (server, peer);
        }
    }
}

/// What to call an entry: a peer's name, a tunnel's short identity, a
/// standard server's address.
pub fn display_name(entry: &ServerEntry) -> String {
    match &entry.peer {
        Some(peer) => peer.name.clone(),
        None => crate::quickconnect::display_server(&entry.url),
    }
}

/// Whether the picker may offer the entry: every server of its own, and a
/// peer its parent still lists that the user has not parked.
pub fn selectable(entry: &ServerEntry) -> bool {
    entry.peer.as_ref().is_none_or(|peer| !peer.missing && !peer.hidden)
}

/// The list in display order — every server in its stored order, each
/// peer directly under the parent it is reached through, a peer whose
/// parent is gone at the end — as indices into the stored list, which is
/// what every action keys on.
pub fn grouped_order(servers: &[ServerEntry]) -> Vec<usize> {
    let mut out = Vec::with_capacity(servers.len());
    let mut placed = vec![false; servers.len()];
    for (i, entry) in servers.iter().enumerate() {
        if entry.peer.is_some() {
            continue;
        }
        out.push(i);
        placed[i] = true;
        for (j, other) in servers.iter().enumerate() {
            if other.peer.as_ref().is_some_and(|p| same_server(&p.parent, &entry.url)) {
                out.push(j);
                placed[j] = true;
            }
        }
    }
    out.extend((0..servers.len()).filter(|&i| !placed[i]));
    out
}

/// Fold a parent's peer list into the config (contract clauses 20–23):
/// a listed peer is matched by id, then by name — the admin removing and
/// re-adding a peer hands out a fresh id, and what named the old one
/// follows it there ([`follow_rename`]; what a running player keeps, by
/// [`renumbered`]) — else appended; a rename updates the label only; a peer
/// no longer listed is flagged missing, never deleted; one listed again is
/// unflagged. Returns whether anything changed.
pub fn reconcile_peers(config: &mut Config, parent: &str, listed: &[(i64, String)]) -> bool {
    let mut changed = false;
    let mut adopted: Vec<(String, String)> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    for (id, name) in listed {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let by_id = config
            .servers
            .iter()
            .position(|e| e.peer.as_ref().is_some_and(|p| same_server(&p.parent, parent) && p.id == *id));
        let found = by_id.or_else(|| {
            // Adoptable: the same name under this parent, whose own id is
            // no longer in the list.
            config.servers.iter().position(|e| {
                e.peer.as_ref().is_some_and(|p| {
                    same_server(&p.parent, parent)
                        && p.name == name
                        && !listed.iter().any(|(other, _)| *other == p.id)
                })
            })
        });
        match found {
            Some(index) => {
                let entry = &mut config.servers[index];
                let peer = entry.peer.as_mut().expect("matched on a peer");
                if peer.id != *id || peer.name != name || peer.missing {
                    let another = peer.id != *id;
                    peer.id = *id;
                    peer.name = name.to_string();
                    peer.missing = false;
                    let was = std::mem::replace(&mut entry.url, peer_identity(parent, *id));
                    if another {
                        adopted.push((was, entry.url.clone()));
                    }
                    changed = true;
                }
                seen.push(index);
            }
            None => {
                config.servers.push(ServerEntry {
                    url: peer_identity(parent, *id),
                    peer: Some(PeerEntry {
                        parent: parent.trim_end_matches('/').to_string(),
                        id: *id,
                        name: name.to_string(),
                        missing: false,
                        hidden: false,
                    }),
                    ..Default::default()
                });
                seen.push(config.servers.len() - 1);
                changed = true;
            }
        }
    }
    for (index, entry) in config.servers.iter_mut().enumerate() {
        if let Some(peer) = entry.peer.as_mut()
            && same_server(&peer.parent, parent)
            && !seen.contains(&index)
            && !peer.missing
        {
            peer.missing = true;
            changed = true;
        }
    }
    for (old, new) in &adopted {
        follow_rename(config, old, new);
    }
    changed
}

/// The peers whose parent lists them under another number in `after` than in
/// `before` (contract clause 22), each by the identity it had and the one it
/// has: of the same name, where the old one is gone and the new one was not
/// there. A server's numbers are never given out twice.
pub fn renumbered(before: &[ServerEntry], after: &[ServerEntry]) -> Vec<(String, String)> {
    let holds = |servers: &[ServerEntry], url: &str| servers.iter().any(|e| same_server(&e.url, url));
    let mut out: Vec<(String, String)> = Vec::new();
    for gone in before.iter().filter(|e| !holds(after, &e.url)) {
        let Some(was) = &gone.peer else { continue };
        let now = after.iter().find(|e| {
            e.peer.as_ref().is_some_and(|p| same_server(&p.parent, &was.parent) && p.name == was.name)
                && !holds(before, &e.url)
                && !out.iter().any(|(_, taken)| *taken == e.url)
        });
        out.extend(now.map(|now| (gone.url.clone(), now.url.clone())));
    }
    out
}

/// Park a peer, or offer it again (contract clause 24). Returns whether the
/// entry was a peer whose flag changed.
pub fn set_peer_hidden(config: &mut Config, url: &str, hidden: bool) -> bool {
    let Some(entry) = config.servers.iter_mut().find(|e| same_server(&e.url, url)) else {
        return false;
    };
    match entry.peer.as_mut() {
        Some(peer) if peer.hidden != hidden => {
            peer.hidden = hidden;
            true
        }
        _ => false,
    }
}

/// serde's `skip_serializing_if` for a bool that is only worth writing when
/// set — an absent key and `false` read back the same.
fn is_false(b: &bool) -> bool {
    !*b
}

/// serde's `skip_serializing_if` for a bool whose absent key reads as set —
/// only `false` is worth writing.
fn is_true(b: &bool) -> bool {
    *b
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credentials {
    #[serde(default = "current_version")]
    pub version: u32,
    #[serde(default, rename = "token")]
    pub tokens: Vec<TokenEntry>,
    /// Quick Connect pairing codes, one per tunnel server. These live here
    /// rather than in config.toml because a code carries the 32-byte secret
    /// that opens the tunnel — knowing it is enough to reach the server.
    #[serde(default, rename = "pairing")]
    pub pairings: Vec<PairingEntry>,
    /// Secrets of a kind this build has no name for. Losing one of these is
    /// worse than losing a setting: this file is the only copy, and a token
    /// deleted here is a sign-in that has to be done again on a machine that
    /// may not be the one in front of you.
    #[serde(flatten)]
    pub extra: Keep,
}

impl Default for Credentials {
    fn default() -> Self {
        Credentials {
            version: SCHEMA_VERSION,
            tokens: Vec::new(),
            pairings: Vec::new(),
            extra: Keep::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenEntry {
    pub server: String,
    pub token: String,
    /// A newer player's notes on this row — an expiry, say. The catch-all on
    /// [`Credentials`] covers whole kinds of secret; this covers the level
    /// below it, because storing a token for one server rewrites every row.
    #[serde(flatten)]
    pub extra: Keep,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairingEntry {
    /// The tunnel identity this code reaches — never a URL.
    pub server: String,
    pub code: String,
    #[serde(flatten)]
    pub extra: Keep,
}

// ── Locations ───────────────────────────────────────────────────────────────

/// Per-user config directory, honoring `MSTREAM_PLAYER_CONFIG_DIR` first —
/// which is also how a portable install keeps everything beside the binary.
pub fn config_dir() -> Result<PathBuf, String> {
    // In the tests the variable names the folder of whichever holds the
    // `testing::Scratch` just then. One without it has a folder to itself.
    #[cfg(test)]
    if let Some(dir) = testing::own_folder() {
        return Ok(dir);
    }
    if let Some(dir) = std::env::var_os("MSTREAM_PLAYER_CONFIG_DIR") {
        return Ok(PathBuf::from(dir));
    }

    // A test that saves outside a `testing::Scratch` must never reach the real
    // folder: one that did reset the player settings of whoever ran the suite.
    let base = if cfg!(test) {
        Some(std::env::temp_dir().join(format!("mstream-player-tests-{}", std::process::id())))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };

    base.map(|b| b.join("mstream-player")).ok_or_else(|| {
        "could not determine a config directory; set MSTREAM_PLAYER_CONFIG_DIR".to_string()
    })
}

pub fn config_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join(CONFIG_FILE))
}

pub fn credentials_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join(CREDENTIALS_FILE))
}

/// Where streaming spool files belong: `MSTREAM_PLAYER_CACHE_DIR` first, then
/// `[cache] dir` from config.toml, then the platform cache directory —
/// deliberately *not* the OS temp dir, which is RAM-backed tmpfs on many
/// Linux systems, where a spooled FLAC silently costs its size in memory.
/// `None` (no usable location at all) lets the engine fall back to OS temp.
/// The saved queue — the rows, the playing one and the position — next to
/// the config (contract clause 39). JSON, since the rows carry the API's
/// own track shape; not precious, so a corrupt file is ignored, never
/// repaired.
pub fn queue_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("queue.json"))
}

/// The saved queue's text, or `None` when there is none.
pub fn load_queue_file() -> Result<Option<String>, String> {
    let path = queue_path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

pub fn save_queue_file(body: &str) -> Result<(), String> {
    write_atomic(&queue_path()?, body, false)
}

/// The saved queue's file as the drive has it — its size and when it was
/// last replaced — so the saver can tell the rows it wrote are still the
/// rows there without reading them back (performance audit #106). `None`
/// for no file, or a platform that keeps no times.
pub fn queue_file_mark() -> Option<(u64, std::time::SystemTime)> {
    let meta = fs::metadata(queue_path().ok()?).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Where the saved queue stands between writes of its rows — the playing
/// row and the seconds into it, naming the rows it belongs to — so the
/// ten-second checkpoint rewrites a few dozen bytes rather than every row
/// (performance audit #106). Read only against `queue.json`.
pub fn queue_place_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("queue-place.json"))
}

pub fn load_queue_place_file() -> Result<Option<String>, String> {
    let path = queue_place_path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

/// Without the flush `queue.json` gets: this file is rewritten every ten
/// seconds of playback, and one a power loss emptied is simply not taken —
/// the rows file's own place stands in, and the rows are never at risk.
pub fn save_queue_place_file(body: &str) -> Result<(), String> {
    write_atomic_as(&queue_place_path()?, body, false, false)
}

/// `stats.json` — the play reporter's outbox and its checkpointed session
/// (play-reporting contract, clause 9), beside the queue's file and as
/// disposable: a corrupt file is ignored, never repaired.
pub fn stats_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("stats.json"))
}

pub fn load_stats_file() -> Result<Option<String>, String> {
    let path = stats_path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

pub fn save_stats_file(body: &str) -> Result<(), String> {
    write_atomic(&stats_path()?, body, false)
}

pub fn delete_stats_file() -> Result<(), String> {
    let path = stats_path()?;
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("could not remove {}: {e}", path.display())),
    }
}

/// `cards.json` — the MP3 player's SD cards this computer has seen, by card
/// id (src/device/card/cards.rs): a cache of what each card's own settings
/// file says, beside stats.json and as disposable: a corrupt file is
/// ignored, and written over at the next save.
pub fn cards_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("cards.json"))
}

pub fn load_cards_file() -> Result<Option<String>, String> {
    let path = cards_path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

pub fn save_cards_file(body: &str) -> Result<(), String> {
    write_atomic(&cards_path()?, body, false)
}

/// `card-plays.json` — the plays read from the MP3 player's SD cards that
/// wait for their server, and what this computer has settled of each
/// card's play log (src/device/card/history.rs), beside stats.json. Not
/// disposable as the cache is: a play mapped through a ledger a sync has
/// since replaced can't be mapped again.
pub fn card_plays_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("card-plays.json"))
}

pub fn load_card_plays_file() -> Result<Option<String>, String> {
    let path = card_plays_path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

pub fn save_card_plays_file(body: &str) -> Result<(), String> {
    write_atomic(&card_plays_path()?, body, false)
}

/// `ytdl.json` — Add from YouTube's jobs, the last ones per server and
/// account, beside the queue's file and as disposable: a corrupt file, or
/// one of another version, is ignored, never repaired — the next save
/// replaces it.
pub fn ytdl_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("ytdl.json"))
}

/// The version `ytdl.json` is written at.
const YTDL_VERSION: u64 = 1;

/// `torrents.json` — what Add torrent sent, the last ones per server and
/// account, beside `ytdl.json` and as disposable: a corrupt file, or one
/// of another version, is ignored, never repaired — the next save
/// replaces it.
pub fn torrents_path() -> Result<PathBuf, String> {
    Ok(config_dir()?.join("torrents.json"))
}

/// The version `torrents.json` is written at.
const TORRENTS_VERSION: u64 = 1;

/// The slot one server and account keep in a slots file (`ytdl.json`,
/// `torrents.json`): the server's identity — never the address it is
/// reached at, which for a tunnel changes per dial — and the account,
/// since a server lists only the caller's own jobs, so another account's
/// saved there would read as gone.
fn slot_key(identity: &str, username: Option<&str>) -> String {
    format!("{}\n{}", identity.trim_end_matches('/'), username.unwrap_or(""))
}

/// A slots file as it stands, or a fresh one when there is none or none
/// this build reads.
fn read_slots_file(path: &Path, version: u64) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("could not read {}: {e}", path.display())),
    };
    match serde_json::from_str(&text) {
        Ok(serde_json::Value::Object(file)) if file.get("version").and_then(serde_json::Value::as_u64) == Some(version) => {
            Ok(file)
        }
        _ => {
            let mut file = serde_json::Map::new();
            file.insert("version".into(), version.into());
            Ok(file)
        }
    }
}

/// One server and account's slot of a slots file: `None` when the file
/// holds none for them, or one this build cannot read.
fn load_slot<T: serde::de::DeserializeOwned>(
    path: &Path,
    version: u64,
    identity: &str,
    username: Option<&str>,
) -> Result<Option<T>, String> {
    let file = read_slots_file(path, version)?;
    let slot = file.get("servers").and_then(|servers| servers.get(slot_key(identity, username)));
    Ok(slot.and_then(|slot| serde_json::from_value(slot.clone()).ok()))
}

/// Write one server and account's slot (`None` drops it), merged into the
/// file as it stands just before: a second player sharing the directory —
/// a `--torrent` window, another build — keeps its servers' slots, and
/// whatever else a newer build keeps there. `what` names the slot's
/// contents in a failure's words.
fn save_slot<T: Serialize>(
    path: &Path,
    version: u64,
    what: &str,
    identity: &str,
    username: Option<&str>,
    slot: Option<&T>,
) -> Result<(), String> {
    let mut file = read_slots_file(path, version)?;
    let servers = file.entry("servers").or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    if !servers.is_object() {
        *servers = serde_json::Value::Object(serde_json::Map::new());
    }
    if let Some(servers) = servers.as_object_mut() {
        let key = slot_key(identity, username);
        match slot {
            Some(slot) => {
                let value = serde_json::to_value(slot).map_err(|e| format!("could not encode {what}: {e}"))?;
                servers.insert(key, value);
            }
            None => {
                servers.remove(&key);
            }
        }
    }
    let body = serde_json::to_string(&file).map_err(|e| format!("could not encode {what}: {e}"))?;
    write_atomic(path, &body, false)
}

/// One server and account's slot of `ytdl.json`: `None` when the file
/// holds none for them, or one this build cannot read.
pub fn load_ytdl_slot<T: serde::de::DeserializeOwned>(
    identity: &str,
    username: Option<&str>,
) -> Result<Option<T>, String> {
    load_slot(&ytdl_path()?, YTDL_VERSION, identity, username)
}

/// Write one server and account's slot of `ytdl.json` (`None` drops it),
/// merged into the file as it stands just before.
pub fn save_ytdl_slot<T: Serialize>(identity: &str, username: Option<&str>, slot: Option<&T>) -> Result<(), String> {
    save_slot(&ytdl_path()?, YTDL_VERSION, "the YouTube jobs", identity, username, slot)
}

/// One server and account's slot of `torrents.json`.
pub fn load_torrent_slot<T: serde::de::DeserializeOwned>(
    identity: &str,
    username: Option<&str>,
) -> Result<Option<T>, String> {
    load_slot(&torrents_path()?, TORRENTS_VERSION, identity, username)
}

/// Write one server and account's slot of `torrents.json` (`None` drops
/// it), merged into the file as it stands just before.
pub fn save_torrent_slot<T: Serialize>(identity: &str, username: Option<&str>, slot: Option<&T>) -> Result<(), String> {
    save_slot(&torrents_path()?, TORRENTS_VERSION, "the torrents sent", identity, username, slot)
}

/// Drop the saved queue: a cleared queue must not come back on the next
/// launch, and neither may one the setting was turned off for.
pub fn delete_queue_file() -> Result<(), String> {
    // The place first: without its rows it is never read anyway.
    for path in [queue_place_path()?, queue_path()?] {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("could not remove {}: {e}", path.display())),
        }
    }
    Ok(())
}

pub fn spool_dir() -> Option<PathBuf> {
    cache_root().map(|root| root.join("spool"))
}

/// Where the optional debug log goes when `MSTREAM_LOG` asks for the
/// default location: a `logs` room in the same cache the spool lives in.
pub fn log_dir() -> Option<PathBuf> {
    cache_root().map(|root| root.join("logs"))
}

/// Where downloaded MP3-player firmware images are kept (src/device): one
/// folder per release tag in the same cache, re-checked against their
/// checksum on every use, so a damaged copy is just downloaded again.
pub fn firmware_dir() -> Option<PathBuf> {
    cache_root().map(|root| root.join("firmware"))
}

fn cache_root() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("MSTREAM_PLAYER_CACHE_DIR") {
        return Some(expand_home(PathBuf::from(dir)));
    }
    // A broken config file must not decide where scratch files go — the
    // player's start-up reports the parse error on its own; here it just
    // means "default".
    if let Ok(config) = load() {
        if let Some(dir) = config.cache.dir {
            return Some(expand_home(dir));
        }
    }
    platform_cache_dir()
}

fn platform_cache_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
    };
    base.map(|b| b.join("mstream-player"))
}

/// Expand a leading `~`, so `dir = "~/scratch"` in config.toml means what the
/// person who wrote it meant.
fn expand_home(path: PathBuf) -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    expand_home_from(path, home)
}

fn expand_home_from(path: PathBuf, home: Option<PathBuf>) -> PathBuf {
    let Some(home) = home else { return path };
    // Owned so the borrow of `path` ends before we may return it.
    let rest: Option<String> = match path.to_str() {
        Some("~") => Some(String::new()),
        Some(s) => s
            .strip_prefix("~/")
            .or_else(|| s.strip_prefix("~\\"))
            .map(str::to_string),
        None => None,
    };
    match rest {
        Some(rest) if rest.is_empty() => home,
        Some(rest) => home.join(rest),
        None => path,
    }
}

// ── Reading and writing ─────────────────────────────────────────────────────

/// Replace a file in one step: write a sibling, then rename over the target.
/// A rename is atomic on both platforms, so a crash mid-write leaves the old
/// contents rather than a truncated file.
fn write_atomic(path: &Path, contents: &str, owner_only: bool) -> Result<(), String> {
    write_atomic_as(path, contents, owner_only, true)
}

/// [`write_atomic`], with the flush to the drive a choice: `durable: false`
/// keeps the rename's atomicity against a crash and skips the flush —
/// for a file whose loss costs nothing (see the queue's place).
fn write_atomic_as(path: &Path, contents: &str, owner_only: bool, durable: bool) -> Result<(), String> {
    use std::io::Write;

    let dir = path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", path.display()))?;
    fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;

    let temp = temp_path(path);
    write_scratch(&temp, owner_only, |file| {
        file.write_all(contents.as_bytes())?;
        // The rename orders itself against the file's *metadata*, not its
        // contents: without this, a power loss just after the rename can
        // leave the new name pointing at a file whose bytes never landed —
        // an empty config where the crash-safety was supposed to leave the
        // old one.
        if durable { file.sync_all() } else { Ok(()) }
    })?;
    fs::rename(&temp, path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        format!("could not replace {}: {e}", path.display())
    })?;
    sweep_abandoned_temps(dir);
    Ok(())
}

/// The scratch file at `temp`, made and filled by `fill`. One that could not
/// be filled is taken away: half a file is of no use, and in half of the
/// credentials there are tokens and pairing codes all the same.
fn write_scratch(
    temp: &Path,
    owner_only: bool,
    fill: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> Result<(), String> {
    let filled = open_scratch(temp, owner_only).and_then(|mut file| {
        if owner_only {
            // One left behind under this name has the mode it was made with.
            restrict_permissions(temp);
        }
        fill(&mut file)
    });
    // The file is closed here: Windows takes away none that is open.
    filled.map_err(|e| {
        let _ = fs::remove_file(temp);
        format!("could not write {}: {e}", temp.display())
    })
}

/// A scratch file, opened empty. One that its owner alone may read is made so,
/// where the system has modes: made by the umask it would be everybody's to
/// read until it was tightened, and theirs to go on reading after.
#[cfg_attr(not(unix), allow(unused_variables))]
fn open_scratch(temp: &Path, owner_only: bool) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if owner_only {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(temp)
}

/// A scratch name beside `path` that no other writer will choose.
///
/// One fixed name (`config.tmp`) was a race with teeth: a CLI `login` and the
/// player saving on exit both wrote that file, and whichever renamed second
/// published a file the other was still halfway through — corruption produced
/// by the crash-safety machinery itself. The process id separates the
/// processes and the counter separates writers inside one.
///
/// It stays in the target's own directory because a rename is only atomic
/// within a file system, and the temp directory is often a different one.
fn temp_path(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let serial = NEXT.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.{}.{serial}.tmp", std::process::id()))
}

/// Delete scratch files a crashed writer left behind.
///
/// Unique names mean nothing overwrites them, so without this they would
/// collect in the config directory forever. Only ones a day old go: a live
/// writer's file is seconds old, and deleting one out from under it would
/// turn someone else's save into an error.
fn sweep_abandoned_temps(dir: &Path) {
    const A_DAY: std::time::Duration = std::time::Duration::from_secs(60 * 60 * 24);
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_temp = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.') && n.ends_with(".tmp"));
        if !is_temp {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .and_then(|t| t.elapsed().map_err(std::io::Error::other))
            .is_ok_and(|age| age > A_DAY);
        if stale {
            let _ = fs::remove_file(&path);
        }
    }
}

/// `secret`: what stands in the file is nobody's to read in a terminal, or
/// in the report it is pasted into, so a fault is told by its line's number
/// and never by the line, as the parser would.
fn read_versioned<T: for<'de> Deserialize<'de>>(
    path: &Path,
    what: &str,
    secret: bool,
) -> Result<Option<T>, String> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("could not read {}: {e}", path.display())),
    };

    // Check the version before deserializing the rest, so a file from a newer
    // player gives a useful answer instead of a field-level parse error.
    #[derive(Deserialize)]
    struct VersionOnly {
        #[serde(default)]
        version: u32,
    }
    if let Ok(VersionOnly { version }) = toml::from_str::<VersionOnly>(&raw) {
        if version > SCHEMA_VERSION {
            return Err(format!(
                "{} is version {version}, and this player understands up to \
                 {SCHEMA_VERSION} — update the player",
                path.display()
            ));
        }
    }

    toml::from_str(&raw).map(Some).map_err(|e: toml::de::Error| {
        let fault = match e.span() {
            Some(span) if secret => {
                let before = &raw.as_bytes()[..span.start.min(raw.len())];
                let line = before.iter().filter(|&&byte| byte == b'\n').count() + 1;
                format!("line {line} cannot be read")
            }
            None if secret => "it cannot be read".to_string(),
            _ => e.to_string(),
        };
        format!("{what} at {} is not valid: {fault}", path.display())
    })
}

pub fn load() -> Result<Config, String> {
    let config: Option<Config> = read_versioned(&config_path()?, "config", false)?;
    match config {
        Some(config) => Ok(config),
        // Nothing yet: fold in whatever the old session file had, so an
        // upgrade doesn't forget the server you were using.
        None => Ok(migrate_legacy_session()?.unwrap_or_default()),
    }
}

/// Write a server entry's Auto DJ library rules (auto-dj contract, clause
/// 51): the sources switched off, and the rating floor and genre filter
/// when the entry has its own. A server not in the file is nothing to save.
pub fn save_dj_library(identity: &str, overrides: &DjLibraryOverrides) -> Result<(), String> {
    let mut config = load()?;
    let Some(entry) = config.servers.iter_mut().find(|e| same_server(&e.url, identity)) else {
        return Ok(());
    };
    entry.dj_sources_off = overrides.sources_off.clone();
    entry.dj_min_rating = overrides.min_rating;
    entry.dj_genre_filter = overrides.genre_filter;
    entry.dj_genre_mode = overrides.genre_mode.clone();
    entry.dj_genres = overrides.genres.clone();
    entry.dj_genre_source = overrides.genre_source.clone();
    save(&config)
}

/// A server's Add from YouTube choices — nothing for a server not in the
/// file, or a peer.
pub fn ytdl_prefs(config: &Config, identity: &str) -> YtdlPrefs {
    config
        .servers
        .iter()
        .find(|e| e.peer.is_none() && same_server(&e.url, identity))
        .map(|e| YtdlPrefs {
            library: e.ytdl_library.clone(),
            layout: e.ytdl_layout.clone(),
            layout_kind: e.ytdl_layout_kind.clone(),
            format: e.ytdl_format.clone(),
        })
        .unwrap_or_default()
}

/// Set a server's Add from YouTube choices, in a config the caller then
/// saves (the GUI's `servers::update_config` loads it fresh first). False
/// when there is no entry to hold them, or it is a peer's.
pub fn set_ytdl_prefs(config: &mut Config, identity: &str, prefs: &YtdlPrefs) -> bool {
    let Some(entry) = config.servers.iter_mut().find(|e| e.peer.is_none() && same_server(&e.url, identity)) else {
        return false;
    };
    entry.ytdl_library = prefs.library.clone();
    entry.ytdl_layout = prefs.layout.clone();
    entry.ytdl_layout_kind = prefs.layout_kind.clone();
    entry.ytdl_format = prefs.format.clone();
    true
}

pub fn save(config: &Config) -> Result<(), String> {
    let body = toml::to_string_pretty(config)
        .map_err(|e| format!("could not encode config: {e}"))?;
    write_atomic(&config_path()?, &body, false)
}

pub fn load_credentials() -> Result<Credentials, String> {
    Ok(read_versioned(&credentials_path()?, "credentials", true)?.unwrap_or_default())
}

pub fn save_credentials(credentials: &Credentials) -> Result<(), String> {
    let body = toml::to_string_pretty(credentials)
        .map_err(|e| format!("could not encode credentials: {e}"))?;
    write_atomic(&credentials_path()?, &body, true)
}

// ── Convenience for callers ─────────────────────────────────────────────────

/// Compare server URLs the way the rest of the client does: trailing slashes
/// don't make two entries different, but nothing else is assumed equivalent.
pub fn same_server(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// The server to reconnect to, if any: the chosen default when one is set
/// and still saved, otherwise the most recently used. Never a connected server
/// that is hidden or no longer shared ([`selectable`]) while another is saved:
/// the picker does not offer it either.
///
/// A `default_server` naming no saved entry falls through to the MRU order
/// rather than failing — the pointer may outlive the entry it named. One that
/// may not be opened just now does too, and stays the default for when it may.
pub fn preferred_server(config: &Config) -> Option<&ServerEntry> {
    config
        .default_server
        .as_deref()
        .and_then(|wanted| config.servers.iter().find(|s| same_server(&s.url, wanted)))
        .filter(|entry| selectable(entry))
        .or_else(|| config.servers.iter().find(|entry| selectable(entry)))
        .or_else(|| config.servers.first())
}

/// Make `url` the server the player opens with, or clear the choice with
/// `None` — the MRU order takes over again.
pub fn set_default_server(config: &mut Config, url: Option<&str>) {
    config.default_server = url.map(str::to_string);
}

/// Forget a server: its entry, its token, and — the irreversible part — its
/// pairing code. A code can only be re-fetched over a live connection by an
/// admin, which is why removal is the ONE flow allowed to drop it (see
/// [`forget_all_tokens`]); callers confirm with the user first.
pub fn remove_server(config: &mut Config, credentials: &mut Credentials, url: &str) {
    // A peer is only reachable through its parent, so the parent's removal
    // takes its peers along (contract clause 28).
    config.servers.retain(|s| {
        !same_server(&s.url, url) && !s.peer.as_ref().is_some_and(|p| same_server(&p.parent, url))
    });
    if config.default_server.as_deref().is_some_and(|d| same_server(d, url)) {
        config.default_server = None;
    }
    credentials.tokens.retain(|entry| !same_server(&entry.server, url));
    credentials.pairings.retain(|entry| !same_server(&entry.server, url));
    // Auto DJ's seed rows go with it (auto-dj clause 66): a server's own and
    // its peers' — or, for a peer's identity, that peer's alone.
    let gone = |row: &SeedPrefs| match peer_identity_parts(url) {
        Some((id, parent)) => same_server(&row.server, parent) && row.peer == Some(id),
        None => same_server(&row.server, url),
    };
    config.player.dj.more_like_pins.retain(|row| !gone(row));
    config.player.dj.less_like_pins.retain(|row| !gone(row));
}


pub fn token_for(credentials: &Credentials, server: &str) -> Option<String> {
    credentials
        .tokens
        .iter()
        .find(|entry| same_server(&entry.server, server))
        .map(|entry| entry.token.clone())
}

/// Record a server as most recently used, keeping any details already known
/// about it.
pub fn touch_server(config: &mut Config, url: &str, username: Option<String>) {
    let position = config.servers.iter().position(|s| same_server(&s.url, url));
    let mut entry = match position {
        Some(index) => config.servers.remove(index),
        None => ServerEntry { url: url.to_string(), ..Default::default() },
    };
    entry.url = url.to_string();
    if username.is_some() {
        entry.username = username;
    }
    config.servers.insert(0, entry);
}

pub fn set_last_path(config: &mut Config, url: &str, path: &str) {
    if let Some(entry) = config.servers.iter_mut().find(|s| same_server(&s.url, url)) {
        entry.last_path = Some(path.to_string());
    }
}

/// Say whose account a saved server is used with. The folder it was left in is
/// that account's: where the name is another than before it goes, and so does
/// that of each connected server read through it, with the same account.
pub fn set_username(config: &mut Config, url: &str, username: Option<String>) {
    let another = |s: &ServerEntry| same_server(&s.url, url) && s.username != username;
    if !config.servers.iter().any(another) {
        return;
    }
    for entry in &mut config.servers {
        if same_server(&entry.url, url) {
            entry.username = username.clone();
            entry.last_path = None;
        } else if entry.peer.as_ref().is_some_and(|peer| same_server(&peer.parent, url)) {
            entry.last_path = None;
        }
    }
}

pub fn store_token(credentials: &mut Credentials, server: &str, token: Option<String>) {
    credentials.tokens.retain(|entry| !same_server(&entry.server, server));
    if let Some(token) = token {
        credentials.tokens.push(TokenEntry {
            server: server.to_string(),
            token,
            extra: Keep::new(),
        });
    }
}

/// The code saved for `server`, but for one that names another: until the end
/// of 2026 a server's own could be written over with the last one's, and its
/// sign-in then went where that code leads.
pub fn pairing_for(credentials: &Credentials, server: &str) -> Option<String> {
    credentials
        .pairings
        .iter()
        .find(|entry| same_server(&entry.server, server))
        .filter(|entry| {
            crate::quickconnect::parse_code(&entry.code).map_or(true, |code| same_server(&code.server_id(), server))
        })
        .map(|entry| entry.code.clone())
}

pub fn store_pairing(credentials: &mut Credentials, server: &str, code: Option<String>) {
    credentials.pairings.retain(|entry| !same_server(&entry.server, server));
    if let Some(code) = code {
        credentials.pairings.push(PairingEntry {
            server: server.to_string(),
            code,
            extra: Keep::new(),
        });
    }
}

/// Forget every token, keeping the server list — signing out shouldn't make
/// the player forget where your music lives.
///
/// Pairing codes are kept for the same reason, and a stronger one: a code can
/// only be fetched over an existing connection by an admin, so discarding it
/// on a routine sign-out could leave someone away from home with no way back
/// in. Removing a tunnel server outright is what should drop its code.
pub fn forget_all_tokens() -> Result<bool, String> {
    let mut credentials = load_credentials()?;
    if credentials.tokens.is_empty() {
        return Ok(false);
    }
    credentials.tokens.clear();
    save_credentials(&credentials)?;
    Ok(true)
}

/// Test scaffolding, here rather than in a test module because the config
/// directory is set by an environment variable — one process-wide switch that
/// every test touching a config file has to take turns holding, whichever
/// module the test lives in.
#[cfg(test)]
pub(crate) mod testing {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    /// Point the config directory at a scratch path for the duration of a
    /// test. Serialised because the override is process-wide.
    pub(crate) struct Scratch {
        pub(crate) dir: PathBuf,
        _guard: std::sync::MutexGuard<'static, ()>,
    }

    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// The folder of a test that saves outside a [`Scratch`], gone with its
    /// thread.
    struct Own(PathBuf);

    thread_local! {
        /// Whether this thread's test holds the [`Scratch`].
        static HOLDS_IT: Cell<bool> = const { Cell::new(false) };
        static OWN: Own = Own::new();
    }

    /// Where this thread's settings are if it is that of a test without a
    /// [`Scratch`]. What such a test saved, mostly by the way, went into the
    /// folder of the one that held it just then: settings broken on purpose
    /// were whole again. libtest names a test's thread after the test. One that
    /// a test starts has another name or none, and goes by the variable.
    pub(super) fn own_folder() -> Option<PathBuf> {
        let a_tests = std::thread::current().name().is_some_and(|name| name.contains("::"));
        (a_tests && !HOLDS_IT.get()).then(|| OWN.with(|own| own.0.clone()))
    }

    impl Own {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let (run, number) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            Own(std::env::temp_dir().join(format!("mstream-player-tests-{run}-{number}")))
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Scratch {
        pub(crate) fn new(name: &str) -> Self {
            let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let dir = std::env::temp_dir().join(format!("mstream-player-test-{name}"));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            // SAFETY: the lock serialises tests that touch this variable.
            unsafe { std::env::set_var("MSTREAM_PLAYER_CONFIG_DIR", &dir) };
            HOLDS_IT.set(true);
            Scratch { dir, _guard: guard }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            HOLDS_IT.set(false);
            unsafe { std::env::remove_var("MSTREAM_PLAYER_CONFIG_DIR") };
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

// ── Migration ───────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct LegacySession {
    server: String,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    token: Option<String>,
}

/// Import the Phase 3 `session.json`, then take it out of the way so this only
/// happens once. Failure is not fatal: the worst case is signing in again.
fn migrate_legacy_session() -> Result<Option<Config>, String> {
    let legacy_path = config_dir()?.join(LEGACY_SESSION_FILE);
    let Ok(raw) = fs::read_to_string(&legacy_path) else {
        return Ok(None);
    };
    let Ok(session) = serde_json::from_str::<LegacySession>(&raw) else {
        return Ok(None);
    };

    let mut config = Config::default();
    touch_server(&mut config, &session.server, session.username);
    save(&config)?;

    if session.token.is_some() {
        let mut credentials = Credentials::default();
        store_token(&mut credentials, &session.server, session.token);
        save_credentials(&credentials)?;
    }

    let _ = fs::rename(&legacy_path, legacy_path.with_extension("json.migrated"));
    Ok(Some(config))
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    // Best effort: an exotic filesystem shouldn't break signing in, but the
    // token file should not be world-readable where we can help it.
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;
    use super::testing::Scratch;

    fn peer_of(parent: &str, id: i64, name: &str) -> ServerEntry {
        ServerEntry {
            url: peer_identity(parent, id),
            peer: Some(PeerEntry {
                parent: parent.into(),
                id,
                name: name.into(),
                missing: false,
                hidden: false,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_parents_peer_list_reconciles_by_id_then_name_and_flags_the_unlisted() {
        // Contract clauses 20–23.
        let mut config = Config::default();
        config.servers.push(ServerEntry { url: "http://attic:3000".into(), ..Default::default() });
        assert!(reconcile_peers(&mut config, "http://attic:3000", &[(3, "Nas".into()), (4, "Loft".into())]));
        assert_eq!(config.servers.len(), 3);
        assert_eq!(config.servers[1].url, "mstream+peer://3@http://attic:3000");
        assert_eq!(config.servers[1].peer.as_ref().unwrap().name, "Nas");

        // Nothing changed: nothing to write.
        assert!(!reconcile_peers(&mut config, "http://attic:3000", &[(3, "Nas".into()), (4, "Loft".into())]));

        // A rename is a new label under the same identity.
        assert!(reconcile_peers(&mut config, "http://attic:3000", &[(3, "The NAS".into()), (4, "Loft".into())]));
        assert_eq!(config.servers[1].peer.as_ref().unwrap().name, "The NAS");
        assert_eq!(config.servers[1].url, "mstream+peer://3@http://attic:3000", "the identity stays");

        // Removed and re-added on the parent under a fresh id: the old
        // record is adopted by name, and all that named it by the old one
        // follows. The player opened on another server than the default, and
        // Auto DJ asked for a number that nothing listed.
        let row = |peer: i64, path: &str| SeedPrefs {
            server: "http://attic:3000".into(),
            peer: Some(peer),
            path: path.into(),
            ..Default::default()
        };
        let (was, now) = ("mstream+peer://3@http://attic:3000", "mstream+peer://9@http://attic:3000");
        set_default_server(&mut config, Some(was));
        (config.player.autodj_server, config.player.autodj_home) = (Some(was.into()), Some(was.into()));
        config.player.dj.more_like_pins = vec![row(3, "a"), row(4, "b")];
        config.player.dj.less_like_pins = vec![row(3, "c")];
        let before = config.servers.clone();
        assert!(reconcile_peers(&mut config, "http://attic:3000", &[(9, "The NAS".into()), (4, "Loft".into())]));
        assert_eq!(config.servers.len(), 3, "adopted, not appended");
        assert_eq!(config.servers[1].peer.as_ref().unwrap().id, 9);
        assert_eq!(config.servers[1].url, now);
        assert_eq!(config.default_server.as_deref(), Some(now));
        assert_eq!((config.player.autodj_server.as_deref(), config.player.autodj_home.as_deref()), (Some(now), Some(now)));
        assert_eq!(config.player.dj.more_like_pins, [row(9, "a"), row(4, "b")], "Loft's stays Loft's");
        assert_eq!(config.player.dj.less_like_pins, [row(9, "c")]);
        assert_eq!(renumbered(&before, &config.servers), [(was.to_string(), now.to_string())]);
        assert!(renumbered(&config.servers, &config.servers).is_empty());

        // Unlisted: flagged missing, never deleted; listed again: unflagged.
        assert!(reconcile_peers(&mut config, "http://attic:3000", &[(9, "The NAS".into())]));
        assert!(config.servers[2].peer.as_ref().unwrap().missing);
        assert_eq!(config.servers.len(), 3);
        assert!(reconcile_peers(&mut config, "http://attic:3000", &[(9, "The NAS".into()), (4, "Loft".into())]));
        assert!(!config.servers[2].peer.as_ref().unwrap().missing);

        // An empty list — the parent stopped browsing — marks them all.
        assert!(reconcile_peers(&mut config, "http://attic:3000", &[]));
        assert!(config.servers.iter().filter_map(|e| e.peer.as_ref()).all(|p| p.missing));
        // Another parent's peers are none of this reconcile's business.
        config.servers.push(peer_of("http://office:3000", 1, "Desk"));
        assert!(!reconcile_peers(&mut config, "http://attic:3000", &[]));
        assert!(!config.servers[3].peer.as_ref().unwrap().missing);
    }

    /// Two of one name, both added again: each old number has a new one of its
    /// own. One that is no longer listed keeps its number and has none, though
    /// another of its name is there; and a server of another parent's is none
    /// of either.
    #[test]
    fn each_old_number_has_the_new_one_that_took_its_place() {
        let attic = "http://attic:3000";
        let mut config = Config::default();
        let list = |config: &mut Config, peers: &[(i64, &str)]| {
            let before = config.servers.clone();
            let peers: Vec<(i64, String)> = peers.iter().map(|(id, name)| (*id, name.to_string())).collect();
            reconcile_peers(config, attic, &peers);
            renumbered(&before, &config.servers)
        };
        let pair = |was: i64, now: i64| (peer_identity(attic, was), peer_identity(attic, now));
        config.servers.push(peer_of("http://office:3000", 8, "Nas"));
        assert!(list(&mut config, &[(3, "Nas"), (5, "Nas")]).is_empty(), "new ones");
        assert_eq!(list(&mut config, &[(9, "Nas"), (11, "Nas")]), [pair(3, 9), pair(5, 11)]);
        assert!(list(&mut config, &[(11, "Nas")]).is_empty(), "9 is not shared any more");
        assert_eq!(list(&mut config, &[(11, "Nas"), (12, "Nas")]), [pair(9, 12)], "and comes back");
        assert!(list(&mut config, &[(12, "Nas")]).is_empty(), "nor 11");
        assert_eq!(list(&mut config, &[(12, "Nas"), (14, "Nas")]), [pair(11, 14)], "12 was there before, and is no new one");
    }

    #[test]
    fn peers_group_under_their_parent_and_leave_with_it() {
        // Contract clauses 4 and 28.
        let mut config = Config {
            servers: vec![
                ServerEntry { url: "http://attic:3000".into(), ..Default::default() },
                ServerEntry { url: "http://office:3000".into(), ..Default::default() },
                peer_of("http://attic:3000", 3, "Nas"),
                peer_of("http://gone:3000", 7, "Orphan"),
            ],
            ..Default::default()
        };
        assert_eq!(grouped_order(&config.servers), [0, 2, 1, 3], "peer under its parent, orphan last");
        assert!(selectable(&config.servers[2]));
        let peer_url = config.servers[2].url.clone();
        assert!(set_peer_hidden(&mut config, &peer_url, true));
        assert!(!selectable(&config.servers[2]));
        assert!(!set_peer_hidden(&mut config, "http://attic:3000", true), "not a peer");

        let mut credentials = Credentials::default();
        remove_server(&mut config, &mut credentials, "http://attic:3000");
        let left: Vec<&str> = config.servers.iter().map(|e| e.url.as_str()).collect();
        assert_eq!(left, ["http://office:3000", "mstream+peer://7@http://gone:3000"]);
        assert_eq!(display_name(&config.servers[1]), "Orphan");
    }

    #[test]
    fn round_trips_config_and_credentials_separately() {
        let scratch = Scratch::new("split");

        let mut config = Config::default();
        config.player.volume = 0.4;
        config.player.repeat = "all".into();
        config.player.autodj = "similar".into();
        config.player.crossfade_seconds = 6.0;
        config.player.gapless = true;
        config.log.write = Some(true);
        config.log.level = "debug".into();
        touch_server(&mut config, "http://host:3000", Some("alice".into()));
        set_last_path(&mut config, "http://host:3000", "music/Artist");
        save(&config).unwrap();

        let mut credentials = Credentials::default();
        store_token(&mut credentials, "http://host:3000", Some("secret-token".into()));
        save_credentials(&credentials).unwrap();

        let loaded = load().unwrap();
        assert_eq!(loaded.player.volume, 0.4);
        assert_eq!(loaded.player.repeat, "all");
        assert_eq!(loaded.player.crossfade_seconds, 6.0);
        assert!(loaded.player.gapless);
        assert_eq!(loaded.log.write, Some(true), "the write switch persists");
        assert_eq!(loaded.log.level, "debug", "and so does the level");
        // Untouched is the absence of the section, not lines saying so.
        let mut quiet = loaded.clone();
        quiet.log.write = None;
        quiet.log.level = String::new();
        assert!(!toml::to_string_pretty(&quiet).unwrap().contains("[log]"));
        assert_eq!(loaded.servers[0].username.as_deref(), Some("alice"));
        assert_eq!(loaded.servers[0].last_path.as_deref(), Some("music/Artist"));

        // The secret is in the other file, and only in the other file.
        let config_text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(config_text.contains("alice"), "the username is a setting");
        assert!(!config_text.contains("secret-token"), "the token is not");
        let credentials_text = fs::read_to_string(scratch.dir.join(CREDENTIALS_FILE)).unwrap();
        assert!(credentials_text.contains("secret-token"));

        assert_eq!(
            token_for(&load_credentials().unwrap(), "http://host:3000/"),
            Some("secret-token".into()),
            "a trailing slash is the same server"
        );
    }

    #[test]
    fn the_seed_pins_round_trip_beside_a_newer_players_keys() {
        let scratch = Scratch::new("seed-pins");
        // Arrays of tables in a table that flattens its unknown keys: a
        // shape the serializer has to order.
        fs::write(
            scratch.dir.join(CONFIG_FILE),
            "version = 1\n\
             \n\
             [player.dj]\n\
             sonic_anchor = \"locked\"\n\
             learn_from_skips = true\n\
             energy_curve = \"rise\"\n\
             \n\
             [[player.dj.more_like_pins]]\n\
             server = \"http://host:3000\"\n\
             path = \"demo/a.mp3\"\n\
             title = \"A\"\n\
             artist = \"Alpha\"\n\
             \n\
             [[player.dj.more_like_pins]]\n\
             server = \"http://host:3000\"\n\
             peer = 4\n\
             path = \"demo/b.mp3\"\n\
             album = \"Bee\"\n\
             \n\
             [[player.dj.less_like_pins]]\n\
             server = \"http://host:3000\"\n\
             path = \"demo/c.mp3\"\n\
             \n\
             [[player.dj.less_like_pins]]\n\
             server = 7\n\
             path = \"demo/odd.mp3\"\n\
             \n\
             [[player.dj.less_like_pins]]\n\
             server = \"http://host:3000\"\n\
             path = \"demo/d.mp3\"\n",
        )
        .unwrap();
        let config = load().unwrap();
        let dj = &config.player.dj;
        let paths = |rows: &[SeedPrefs]| rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>();
        assert!(dj.learn_from_skips && !dj.clear_pins_on_queue_clear);
        assert_eq!(paths(&dj.more_like_pins), ["demo/a.mp3", "demo/b.mp3"], "in order");
        assert_eq!((dj.more_like_pins[1].peer, dj.more_like_pins[1].album.as_deref()), (Some(4), Some("Bee")));
        assert_eq!(dj.more_like_pins[0].artist.as_deref(), Some("Alpha"));
        assert_eq!(paths(&dj.less_like_pins), ["demo/c.mp3", "demo/d.mp3"], "a row that does not read goes, not the file");
        assert_eq!(dj.extra.get("energy_curve").and_then(toml::Value::as_str), Some("rise"));

        save(&config).unwrap();
        let raw = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(raw.contains("[[player.dj.more_like_pins]]") && raw.contains("[[player.dj.less_like_pins]]"), "{raw}");
        let again = load().unwrap();
        assert_eq!(again.player.dj, config.player.dj, "the file loads back whole:\n{raw}");

        // Nothing pinned writes no list at all.
        let mut bare = again;
        bare.player.dj.more_like_pins.clear();
        bare.player.dj.less_like_pins.clear();
        save(&bare).unwrap();
        let raw = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(!raw.contains("like_pins"), "{raw}");
    }

    /// A sign-in's line that lost its closing quote was printed whole, token
    /// or pairing code and all, by every command that reads the file.
    #[test]
    fn a_broken_line_of_the_credentials_is_told_by_its_number() {
        let scratch = Scratch::new("credentials-broken-line");
        let _ = &scratch;
        // Two that are no lines of such a file, and one that is, of the wrong kind.
        for (line, numbered) in [("token = \"s3cret-token", true), ("token = 5 s3cret-token", true), ("token = [\"s3cret-token\"]", false)] {
            let body = format!("[[token]]\nserver = \"http://attic.local:3000\"\n{line}\n");
            fs::write(credentials_path().unwrap(), body).unwrap();
            let said = load_credentials().map(|_| ()).expect_err(line);
            assert!(said.contains("cannot be read") && !said.contains("s3cret"), "{said}");
            assert!(!numbered || said.contains("line 3 "), "{said}");
        }
    }

    /// What Stay close keeps (auto-dj clause 66, decision 36): a row the
    /// user did not pin says so, an unpinned skip carries its Drift time,
    /// and a row from before the flag is a pin, written as it always was.
    #[test]
    fn a_kept_rows_pin_and_clock_go_through_the_file_and_an_old_row_is_a_pin() {
        let scratch = Scratch::new("seed-rows-kept");
        fs::write(
            scratch.dir.join(CONFIG_FILE),
            "version = 1\n\
             \n\
             [player.dj]\n\
             sonic_anchor = \"locked\"\n\
             \n\
             [[player.dj.more_like_pins]]\n\
             server = \"http://host:3000\"\n\
             path = \"demo/old.mp3\"\n\
             \n\
             [[player.dj.more_like_pins]]\n\
             server = \"http://host:3000\"\n\
             path = \"demo/pick.mp3\"\n\
             pinned = false\n\
             \n\
             [[player.dj.less_like_pins]]\n\
             server = \"http://host:3000\"\n\
             path = \"demo/skip.mp3\"\n\
             pinned = false\n\
             drift_ms = 300000\n\
             \n\
             [[player.dj.less_like_pins]]\n\
             server = \"http://host:3000\"\n\
             path = \"demo/junk-flag.mp3\"\n\
             pinned = \"no\"\n\
             \n\
             [[player.dj.less_like_pins]]\n\
             server = \"http://host:3000\"\n\
             path = \"demo/junk-clock.mp3\"\n\
             pinned = false\n\
             drift_ms = -3\n",
        )
        .unwrap();
        let config = load().unwrap();
        let dj = &config.player.dj;
        let rows = |rows: &[SeedPrefs]| rows.iter().map(|r| (r.path.clone(), r.pinned, r.drift_ms)).collect::<Vec<_>>();
        assert_eq!(
            rows(&dj.more_like_pins),
            [("demo/old.mp3".to_string(), true, None), ("demo/pick.mp3".to_string(), false, None)],
            "a row without the flag is a pin"
        );
        assert_eq!(
            rows(&dj.less_like_pins),
            [("demo/skip.mp3".to_string(), false, Some(300_000))],
            "a row that does not read goes, not the file"
        );

        save(&config).unwrap();
        let raw = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert_eq!(raw.matches("pinned = false").count(), 2, "{raw}");
        assert_eq!(raw.matches("drift_ms = 300000").count(), 1, "{raw}");
        assert_eq!(raw.matches("drift_ms").count(), 1, "{raw}");
        let old = raw.split("[[player.dj.").find(|table| table.contains("demo/old.mp3")).expect("the old row");
        assert!(!old.contains("pinned"), "a pin is written as before:\n{raw}");
        let again = load().unwrap();
        assert_eq!(again.player.dj, config.player.dj, "the file loads back whole:\n{raw}");
    }

    #[test]
    fn the_seed_pins_follow_a_rename_and_leave_with_their_server() {
        let row = |server: &str, peer: Option<i64>, path: &str| SeedPrefs {
            server: server.into(),
            peer,
            path: path.into(),
            ..Default::default()
        };
        let mut config = Config::default();
        config.player.dj.more_like_pins = vec![
            row("http://old:3000", None, "a"),
            row("http://old:3000/", Some(4), "b"),
            row("http://else:3000", None, "c"),
        ];
        config.player.dj.less_like_pins = vec![row("http://old:3000", Some(4), "d")];
        follow_rename(&mut config, "http://old:3000", "http://new:3000");
        let servers: Vec<&str> = config.player.dj.more_like_pins.iter().map(|r| r.server.as_str()).collect();
        assert_eq!(servers, ["http://new:3000", "http://new:3000", "http://else:3000"], "a peer's row names its parent");
        assert_eq!(config.player.dj.less_like_pins[0].server, "http://new:3000");

        // A peer forgotten by its identity takes its own rows alone…
        let mut credentials = Credentials::default();
        remove_server(&mut config, &mut credentials, &peer_identity("http://new:3000", 4));
        let left: Vec<&str> = config.player.dj.more_like_pins.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(left, ["a", "c"]);
        assert!(config.player.dj.less_like_pins.is_empty());
        // …and a server takes its own and its peers'.
        config.player.dj.less_like_pins = vec![row("http://new:3000", Some(9), "e")];
        remove_server(&mut config, &mut credentials, "http://new:3000");
        let left: Vec<&str> = config.player.dj.more_like_pins.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(left, ["c"]);
        assert!(config.player.dj.less_like_pins.is_empty());
    }

    #[test]
    fn the_sections_the_terminal_player_before_the_gui_read_survive_a_save() {
        let scratch = Scratch::new("retired-sections");
        // A file from a release that still had the terminal player's own
        // settings. This player reads none of them, and an older release
        // sharing the directory still does: a save must leave them as they
        // were written.
        fs::write(
            scratch.dir.join(CONFIG_FILE),
            "version = 1\n\
             \n\
             [player]\n\
             volume = 0.5\n\
             \n\
             [theme]\n\
             accent = \"#ff8800\"\n\
             \n\
             [display]\n\
             glyphs = \"legacy\"\n\
             miller_columns = 3\n\
             \n\
             [mouse]\n\
             enabled = false\n\
             \n\
             [keys]\n\
             next-track = [\"b\"]\n\
             clear-queue = []\n",
        )
        .unwrap();

        let mut config = load().unwrap();
        config.player.adopt(PlayerPrefs { volume: 0.8, ..PlayerPrefs::default() });
        save(&config).unwrap();

        let again = load().unwrap();
        assert_eq!(again.player.volume, 0.8, "this player's own setting is the one it chose");
        let section = |name: &str| again.extra.get(name).and_then(toml::Value::as_table).cloned().unwrap_or_default();
        assert_eq!(section("theme").get("accent").and_then(toml::Value::as_str), Some("#ff8800"));
        assert_eq!(section("display").get("glyphs").and_then(toml::Value::as_str), Some("legacy"));
        assert_eq!(section("display").get("miller_columns").and_then(toml::Value::as_integer), Some(3));
        assert_eq!(section("mouse").get("enabled").and_then(toml::Value::as_bool), Some(false));
        let keys = section("keys");
        let bound = |action: &str| keys.get(action).and_then(toml::Value::as_array).map(Vec::len);
        assert_eq!(bound("next-track"), Some(1));
        assert_eq!(bound("clear-queue"), Some(0), "an action with its keys taken away stays that way");
    }

    #[test]
    fn settings_this_player_has_never_heard_of_survive_its_save() {
        let scratch = Scratch::new("unknown-keys");
        // A file written by a newer player. The schema version is deliberately
        // unchanged, because the policy at the top of this file promises that
        // added optional fields don't bump it — which is exactly what puts
        // this file in front of this binary.
        // This test's example future key keeps coming true: it was
        // `crossfade_seconds` until Phase C3 shipped it, then `gapless`
        // until C4 did. `replaygain` now carries the torch. Its example
        // unknown section did too: `[visualizer]` was one until the window's
        // tuning panel made it real, and `[lyrics]` stands in for it now —
        // while `mode` rides along inside the real one.
        fs::write(
            scratch.dir.join(CONFIG_FILE),
            "version = 1\n\
             lyrics_offset = 250\n\
             \n\
             [player]\n\
             volume = 0.5\n\
             crossfade_seconds = 4\n\
             replaygain = \"album\"\n\
             \n\
             [player.dj]\n\
             energy_curve = \"rising\"\n\
             \n\
             [lyrics]\n\
             source = \"embedded\"\n\
             \n\
             [visualizer]\n\
             mode = \"bars\"\n",
        )
        .unwrap();

        // Exactly what a run does: read at startup, write back on the way
        // out — except that the player rebuilds the settings it owns from
        // its live state, which is where a preserved key gets dropped again
        // if `adopt` isn't in the path.
        let mut config = load().unwrap();
        // A hand-written integer where the field is an f32: the file's
        // stated design goal is "fixable in an editor", and a person writes
        // 4, not 4.0. Pinned here, on the load, so a stricter future
        // deserializer cannot quietly turn that into a whole-file refusal.
        assert_eq!(config.player.crossfade_seconds, 4.0);
        // This file predates the gapless key entirely, so it gets the C6
        // default: on. A file that explicitly said false would keep false.
        assert!(config.player.gapless, "a keyless config gets gapless by default");
        config.player.adopt(PlayerPrefs { volume: 0.8, ..PlayerPrefs::default() });
        save(&config).unwrap();

        // Read it back the way the next run would. Each key has to be in the
        // table it came from: "somewhere in the file" would also be true of a
        // key that had fallen into the wrong section.
        let again = load().unwrap();
        let int = |t: &Keep, k: &str| t.get(k).and_then(toml::Value::as_integer);
        assert_eq!(int(&again.extra, "lyrics_offset"), Some(250));
        assert!(again.extra.contains_key("lyrics"), "a whole unknown section survived");
        assert_eq!(
            again.visualizer.extra.get("mode").and_then(toml::Value::as_str),
            Some("bars"),
            "an unknown key in a known section survived"
        );
        assert_eq!(
            again.player.extra.get("replaygain").and_then(toml::Value::as_str),
            Some("album")
        );
        assert_eq!(
            again.player.dj.extra.get("energy_curve").and_then(toml::Value::as_str),
            Some("rising")
        );
        // And this player's own setting is the one it just chose.
        assert_eq!(again.player.volume, 0.8);

        let raw = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(raw.contains("[lyrics]"), "written as a section, not inlined:\n{raw}");
        assert!(raw.contains("[visualizer]"), "and the known section too:\n{raw}");
    }

    #[test]
    fn the_discover_rooms_tab_round_trips_and_stays_out_of_the_file_when_unset() {
        let scratch = Scratch::new("discover-tab");
        save(&Config::default()).unwrap();
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(!text.contains("discover_tab"), "no tab chosen, nothing written: {text}");

        let mut config = Config::default();
        config.gui.discover_tab = Some("peers".into());
        save(&config).unwrap();
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(text.contains("[gui]") && text.contains("discover_tab = \"peers\""), "{text}");
        assert_eq!(load().unwrap().gui.discover_tab.as_deref(), Some("peers"));

        // Beside a key a newer player wrote into the same section.
        fs::write(scratch.dir.join(CONFIG_FILE), "[gui]\ndiscover_tab = \"network\"\nzoom = 2\n").unwrap();
        let loaded = load().unwrap();
        assert_eq!(loaded.gui.discover_tab.as_deref(), Some("network"));
        assert_eq!(loaded.gui.extra.get("zoom").and_then(toml::Value::as_integer), Some(2));
    }

    #[test]
    fn the_discover_rooms_window_round_trips_beside_the_tab() {
        let scratch = Scratch::new("discover-window");
        save(&Config::default()).unwrap();
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(!text.contains("discover_window"), "no window chosen, nothing written: {text}");

        let mut config = Config::default();
        config.gui.discover_tab = Some("library".into());
        config.gui.discover_window = Some(0);
        save(&config).unwrap();
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(text.contains("[gui]") && text.contains("discover_window = 0"), "{text}");
        let loaded = load().unwrap();
        assert_eq!((loaded.gui.discover_window, loaded.gui.discover_tab.as_deref()), (Some(0), Some("library")));
    }

    #[test]
    fn the_genres_rooms_kind_round_trips_and_an_unknown_word_reads_as_tags() {
        use crate::api::types::GenreSource;
        let scratch = Scratch::new("genre-source");
        save(&Config::default()).unwrap();
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(!text.contains("genre_source"), "no kind chosen, nothing written: {text}");

        let mut config = Config::default();
        config.gui.genre_source = Some(GenreSource::Model.as_str().into());
        save(&config).unwrap();
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(text.contains("[gui]") && text.contains("genre_source = \"model\""), "{text}");
        let loaded = load().unwrap();
        assert_eq!(GenreSource::from_name(loaded.gui.genre_source.as_deref()), GenreSource::Model);
        assert_eq!(GenreSource::from_name(Some("both")), GenreSource::Both);
        assert_eq!(GenreSource::from_name(Some("moods")), GenreSource::Tag, "a word this build does not know");
        assert_eq!(GenreSource::from_name(None), GenreSource::Tag);
    }

    #[test]
    fn the_visualizers_choices_round_trip_and_an_untouched_window_writes_nothing() {
        let scratch = Scratch::new("visualizer");
        save(&Config::default()).unwrap();
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(!text.contains("[visualizer"), "nothing tuned, nothing written: {text}");

        let mut config = Config::default();
        config.visualizer.preset = Some("05-hex-marching.glsl".into());
        config.visualizer.min_db = Some(-80.0);
        config.visualizer.smoothing = Some(0.5);
        let knobs = config.visualizer.knobs.entry("01-spectrum-bars.glsl".into()).or_default();
        knobs.insert("bars".into(), 48.0);
        save(&config).unwrap();
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(!text.contains("max_db"), "an unset value stays out of the file: {text}");
        assert!(text.contains("[visualizer.knobs.\"01-spectrum-bars.glsl\"]"), "{text}");

        let loaded = load().unwrap();
        assert_eq!(loaded.visualizer, config.visualizer);

        // Hand-written, a knob is a whole number more often than not.
        fs::write(
            scratch.dir.join(CONFIG_FILE),
            "[visualizer.knobs.\"01-spectrum-bars.glsl\"]\nbars = 48\n",
        )
        .unwrap();
        assert_eq!(load().unwrap().visualizer.knobs["01-spectrum-bars.glsl"]["bars"], 48.0);
    }

    #[test]
    fn an_unknown_credential_kind_is_not_dropped_on_sign_out() {
        let scratch = Scratch::new("unknown-credentials");
        fs::write(
            scratch.dir.join(CREDENTIALS_FILE),
            "version = 1\n\
             \n\
             [[token]]\n\
             server = \"http://host:3000\"\n\
             token = \"t\"\n\
             \n\
             [[api_key]]\n\
             server = \"http://host:3000\"\n\
             key = \"newer-players-secret\"\n",
        )
        .unwrap();

        assert!(forget_all_tokens().unwrap(), "there was a token to forget");
        let raw = fs::read_to_string(scratch.dir.join(CREDENTIALS_FILE)).unwrap();
        assert!(!raw.contains("token = \"t\""), "signing out forgets the token");
        assert!(
            raw.contains("newer-players-secret"),
            "and nothing else — this is the only copy:\n{raw}"
        );
    }

    #[test]
    fn a_newer_players_note_on_a_token_survives_storing_another() {
        // The catch-all on Credentials covers kinds of secret this build has
        // no name for; this is the level below it. A newer player annotating
        // its rows — an expiry on a token, a label on a pairing — hands this
        // binary a row it half-understands, and storing a token for some
        // *other* server rewrites every row it is holding.
        let scratch = Scratch::new("token-notes");
        fs::write(
            scratch.dir.join(CREDENTIALS_FILE),
            "version = 1\n\
             \n\
             [[token]]\n\
             server = \"http://host:3000\"\n\
             token = \"t\"\n\
             expires = 1234567890\n\
             \n\
             [[pairing]]\n\
             server = \"mstream+iroh://endpointabc\"\n\
             code = \"c\"\n\
             label = \"the attic machine\"\n",
        )
        .unwrap();

        let mut credentials = load_credentials().unwrap();
        store_token(&mut credentials, "http://elsewhere:3000", Some("t2".into()));
        save_credentials(&credentials).unwrap();

        let raw = fs::read_to_string(scratch.dir.join(CREDENTIALS_FILE)).unwrap();
        assert!(raw.contains("expires = 1234567890"), "the note went with the row:\n{raw}");
        assert!(raw.contains("the attic machine"), "the pairing's label too:\n{raw}");
        assert!(raw.contains("token = \"t\""), "and the row itself is still there");
    }

    #[test]
    fn two_writers_never_share_a_temp_file() {
        // One fixed temp name means the second writer renames the first
        // writer's half-written file into place: corruption produced by the
        // crash-safety machinery itself. A CLI `login` while the player exits
        // is enough.
        let target = std::env::temp_dir().join("mstream-player-test-temps/config.toml");
        let first = temp_path(&target);
        let second = temp_path(&target);
        assert_ne!(first, second, "two writers picked the same temp file");
        assert_eq!(first.parent(), target.parent(), "the rename has to stay on one volume");
    }

    #[test]
    fn a_newer_schema_is_refused_with_advice() {
        let scratch = Scratch::new("newer");
        fs::write(scratch.dir.join(CONFIG_FILE), "version = 99\n").unwrap();
        let err = load().unwrap_err();
        assert!(err.contains("update the player"), "got: {err}");
    }

    #[test]
    fn a_missing_config_is_not_an_error() {
        let _scratch = Scratch::new("missing");
        let config = load().unwrap();
        assert!(config.servers.is_empty());
        assert_eq!(config.player, PlayerPrefs::default());
    }

    #[test]
    fn a_hand_written_file_without_a_version_line_still_loads() {
        let scratch = Scratch::new("versionless");
        // What someone reaching for an editor actually writes: the section
        // they came for, and nothing else. Refusing this would make every
        // later start fail over a line the docs never told them to add.
        fs::write(
            scratch.dir.join(CONFIG_FILE),
            "[player]\nvolume = 0.5\n\n[[server]]\nurl = \"http://host:3000\"\n",
        )
        .unwrap();
        let config = load().unwrap();
        assert_eq!(config.version, SCHEMA_VERSION, "read as the current schema");
        assert_eq!(config.player.volume, 0.5);
        assert_eq!(config.servers.len(), 1, "the rest of the file survived");

        fs::write(
            scratch.dir.join(CREDENTIALS_FILE),
            "[[token]]\nserver = \"http://host:3000\"\ntoken = \"t\"\n",
        )
        .unwrap();
        assert_eq!(load_credentials().unwrap().tokens.len(), 1);

        // Saving puts the line back, so the file self-heals on the way out.
        save(&load().unwrap()).unwrap();
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(text.contains("version = 1"), "got: {text}");
    }

    #[test]
    fn writing_leaves_no_temp_file_behind() {
        let scratch = Scratch::new("atomic");
        save(&Config::default()).unwrap();
        let leftovers: Vec<_> = fs::read_dir(&scratch.dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "found {leftovers:?}");
    }

    /// A write that failed (a full disk) left what it had got down under the
    /// scratch name, tokens and pairing codes among it, until a write a day
    /// later swept it up.
    #[test]
    fn a_write_that_fails_leaves_no_scratch_file() {
        use std::io::Write;
        let scratch = Scratch::new("failed-write");
        let temp = temp_path(&scratch.dir.join(CREDENTIALS_FILE));
        let failed = write_scratch(&temp, true, |file| {
            file.write_all(b"[[token]]\n")?;
            Err(std::io::Error::other("the disk is full"))
        });
        assert_eq!(failed, Err(format!("could not write {}: the disk is full", temp.display())));
        assert!(!temp.exists(), "{} is left", temp.display());
    }

    /// The copy the credentials are written through was made by the umask, as
    /// a rule for every user the folder lets in to read, and became its
    /// owner's alone once the tokens stood in it.
    #[cfg(unix)]
    #[test]
    fn the_credentials_scratch_file_is_its_owners_alone_before_a_byte_is_in_it() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("scratch-mode");
        let temp = temp_path(&scratch.dir.join(CREDENTIALS_FILE));
        let mode = |file: &fs::File| file.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&open_scratch(&temp, true).unwrap()), 0o600, "as it is made");
        // One left behind under the same name is tightened, not trusted.
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o644)).unwrap();
        let written = write_scratch(&temp, true, |file| {
            assert_eq!(mode(file), 0o600, "one left behind, as it is written to");
            Ok(())
        });
        assert_eq!(written, Ok(()));
    }

    #[test]
    fn the_most_recent_server_comes_first() {
        let mut config = Config::default();
        touch_server(&mut config, "http://one:3000", None);
        touch_server(&mut config, "http://two:3000", None);
        touch_server(&mut config, "http://one:3000", Some("alice".into()));

        assert_eq!(config.servers.len(), 2, "revisiting doesn't duplicate");
        assert_eq!(preferred_server(&config).unwrap().url, "http://one:3000");
        assert_eq!(config.servers[0].username.as_deref(), Some("alice"));
    }

    #[test]
    fn a_default_server_outranks_the_mru_order() {
        let mut config = Config::default();
        touch_server(&mut config, "http://one:3000", None);
        touch_server(&mut config, "http://two:3000", None);
        assert_eq!(preferred_server(&config).unwrap().url, "http://two:3000");

        set_default_server(&mut config, Some("http://one:3000"));
        assert_eq!(preferred_server(&config).unwrap().url, "http://one:3000");

        // A default pointing at nothing saved falls back rather than failing.
        set_default_server(&mut config, Some("http://gone:3000"));
        assert_eq!(preferred_server(&config).unwrap().url, "http://two:3000");
    }

    /// The player opened on a connected server that its parent shares no more,
    /// or that the user had hidden, where that was the default or the last one
    /// browsed: every press was an error, and the picker did not list it. It
    /// stays the default, and is opened again once it may be.
    #[test]
    fn the_player_opens_on_no_server_that_may_not_be_picked() {
        let attic = "http://attic:3000";
        let nas = peer_identity(attic, 3);
        let mut config = Config::default();
        touch_server(&mut config, "http://office:3000", None);
        touch_server(&mut config, attic, None);
        config.servers.insert(0, peer_of(attic, 3, "Nas"));
        let opens = |config: &Config| preferred_server(config).unwrap().url.clone();
        assert_eq!(opens(&config), nas, "the last one browsed");
        for default in [None, Some(&*nas)] {
            set_default_server(&mut config, default);
            let away: [fn(&mut PeerEntry, bool); 2] = [|peer, yes| peer.missing = yes, |peer, yes| peer.hidden = yes];
            for flag in away {
                flag(config.servers[0].peer.as_mut().unwrap(), true);
                assert_eq!(opens(&config), attic);
                assert_eq!(config.default_server.as_deref(), default, "nothing is unset");
                flag(config.servers[0].peer.as_mut().unwrap(), false);
                assert_eq!(opens(&config), nas);
            }
        }
        // Nothing else is saved: it says itself why it does not answer.
        config.servers.truncate(1);
        config.servers[0].peer.as_mut().unwrap().missing = true;
        assert_eq!(opens(&config), nas);
    }

    #[test]
    fn removing_a_server_forgets_its_secrets_and_its_default_slot() {
        let mut config = Config::default();
        let mut credentials = Credentials::default();
        touch_server(&mut config, "http://one:3000", Some("alice".into()));
        touch_server(&mut config, "mstream+iroh://endpointabc", None);
        set_default_server(&mut config, Some("http://one:3000"));
        store_token(&mut credentials, "http://one:3000", Some("jwt".into()));
        store_pairing(&mut credentials, "mstream+iroh://endpointabc", Some("mstr1:code".into()));

        remove_server(&mut config, &mut credentials, "http://one:3000");
        assert_eq!(config.servers.len(), 1);
        assert_eq!(config.default_server, None, "the default slot doesn't dangle");
        assert_eq!(token_for(&credentials, "http://one:3000"), None);

        remove_server(&mut config, &mut credentials, "mstream+iroh://endpointabc");
        assert!(config.servers.is_empty());
        assert_eq!(pairing_for(&credentials, "mstream+iroh://endpointabc"), None);
    }

    #[test]
    fn self_signed_rides_the_entry_and_round_trips() {
        let scratch = Scratch::new("self-signed");
        let _ = &scratch;
        let mut config = Config::default();
        touch_server(&mut config, "https://attic.local:3000", None);
        config.servers[0].self_signed = true;
        touch_server(&mut config, "https://office.local:3000", None);
        save(&config).unwrap();

        let reloaded = load().unwrap();
        let flag = |url: &str| {
            reloaded.servers.iter().any(|s| same_server(&s.url, url) && s.self_signed)
        };
        assert!(flag("https://attic.local:3000/"));
        assert!(!flag("https://office.local:3000"));
        // Only the entry that opted in carries the key at all.
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert_eq!(text.matches("self_signed").count(), 1);
    }

    #[test]
    fn add_from_youtubes_choices_ride_the_entry_and_a_newer_key_beside_them_survives() {
        let scratch = Scratch::new("ytdl-prefs");
        // A newer player's key beside them (`ytdl_quality`), on the entry
        // and in the file's own order.
        fs::write(
            scratch.dir.join(CONFIG_FILE),
            "version = 1\n\
             \n\
             [[server]]\n\
             url = \"mstream+iroh://endpointabc\"\n\
             username = \"paul\"\n\
             ytdl_library = \"Music\"\n\
             ytdl_layout = \"Discovery/{{ARTIST}}\"\n\
             ytdl_layout_kind = \"discover\"\n\
             ytdl_format = \"opus\"\n\
             ytdl_quality = \"best\"\n\
             \n\
             [[server]]\n\
             url = \"http://office.local:3000\"\n",
        )
        .unwrap();
        let mut config = load().unwrap();
        let tunnel = "mstream+iroh://endpointabc/";
        let prefs = ytdl_prefs(&config, tunnel);
        assert_eq!(
            prefs,
            YtdlPrefs {
                library: Some("Music".into()),
                layout: Some("Discovery/{{ARTIST}}".into()),
                layout_kind: Some("discover".into()),
                format: Some("opus".into()),
            },
            "found by identity, a trailing slash or not"
        );
        assert_eq!(ytdl_prefs(&config, "http://office.local:3000"), YtdlPrefs::default());

        // The server refused the format: it is cleared, the rest kept.
        assert!(set_ytdl_prefs(&mut config, tunnel, &YtdlPrefs { format: None, ..prefs.clone() }));
        save(&config).unwrap();
        let again = load().unwrap();
        assert_eq!(ytdl_prefs(&again, tunnel), YtdlPrefs { format: None, ..prefs });
        assert_eq!(again.servers[0].extra.get("ytdl_quality").and_then(toml::Value::as_str), Some("best"));
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(!text.contains("ytdl_format"), "an unset choice stays out of the file:\n{text}");
        assert_eq!(text.matches("ytdl_library").count(), 1, "only the entry that has one:\n{text}");

        // Nothing to hold them: a server not saved, or a peer.
        let mut config = again;
        config.servers.push(ServerEntry {
            url: peer_identity("http://office.local:3000", 3),
            peer: Some(PeerEntry { parent: "http://office.local:3000".into(), id: 3, name: "Nas".into(), missing: false, hidden: false }),
            ..Default::default()
        });
        let any = YtdlPrefs { library: Some("Music".into()), ..YtdlPrefs::default() };
        assert!(!set_ytdl_prefs(&mut config, &peer_identity("http://office.local:3000", 3), &any));
        assert!(!set_ytdl_prefs(&mut config, "http://attic.local:3000", &any));
        assert!(config.servers.iter().all(|e| e.peer.is_none() || e.ytdl_library.is_none()));
    }

    #[test]
    fn the_youtube_jobs_keep_a_slot_per_server_and_account_and_merge_on_write() {
        let scratch = Scratch::new("ytdl-jobs");
        let attic = "http://attic.local:3000/";
        assert_eq!(load_ytdl_slot::<serde_json::Value>(attic, Some("paul")).unwrap(), None, "no file yet");
        save_ytdl_slot(attic, Some("paul"), Some(&serde_json::json!({ "jobs": [{ "id": "a" }] }))).unwrap();
        assert_eq!(
            load_ytdl_slot::<serde_json::Value>("http://attic.local:3000", Some("paul")).unwrap(),
            Some(serde_json::json!({ "jobs": [{ "id": "a" }] })),
            "the identity, a trailing slash or not"
        );
        assert_eq!(load_ytdl_slot::<serde_json::Value>(attic, None).unwrap(), None, "another account's slot");
        assert_eq!(load_ytdl_slot::<serde_json::Value>(attic, Some("anna")).unwrap(), None);

        // Another player sharing the directory writes its own server, and a
        // newer build a key of its own; then this one saves again.
        let path = scratch.dir.join("ytdl.json");
        let mut file: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        file["servers"]["mstream+iroh://endpointabc\n"] = serde_json::json!({ "jobs": [{ "id": "b" }] });
        file["pins"] = serde_json::json!(["x"]);
        fs::write(&path, file.to_string()).unwrap();
        save_ytdl_slot(attic, Some("paul"), Some(&serde_json::json!({ "jobs": [] }))).unwrap();
        assert_eq!(
            load_ytdl_slot::<serde_json::Value>("mstream+iroh://endpointabc", None).unwrap(),
            Some(serde_json::json!({ "jobs": [{ "id": "b" }] })),
            "the other writer's slot survived"
        );
        let file: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((file["version"].clone(), file["pins"].clone()), (serde_json::json!(1), serde_json::json!(["x"])));
        assert_eq!(file["servers"]["http://attic.local:3000\npaul"], serde_json::json!({ "jobs": [] }));

        // A slot this build cannot read is none; dropping one leaves the rest.
        assert_eq!(load_ytdl_slot::<Vec<u32>>(attic, Some("paul")).unwrap(), None);
        save_ytdl_slot::<serde_json::Value>(attic, Some("paul"), None).unwrap();
        assert_eq!(load_ytdl_slot::<serde_json::Value>(attic, Some("paul")).unwrap(), None);
        assert!(load_ytdl_slot::<serde_json::Value>("mstream+iroh://endpointabc", None).unwrap().is_some());
    }

    #[test]
    fn a_corrupt_or_newer_youtube_jobs_file_is_ignored_and_replaced() {
        let scratch = Scratch::new("ytdl-corrupt");
        let path = scratch.dir.join("ytdl.json");
        let attic = "http://attic.local:3000";
        for unreadable in [
            "{\"version\": 1, \"servers\": {\"http://attic.local:3000\\n\": ".to_string(),
            serde_json::json!({ "version": 2, "servers": { "http://attic.local:3000\n": { "jobs": [] } } }).to_string(),
            "[]".to_string(),
        ] {
            fs::write(&path, &unreadable).unwrap();
            assert_eq!(load_ytdl_slot::<serde_json::Value>(attic, None).unwrap(), None, "{unreadable}");
            // Never repaired: the next save writes a fresh file.
            save_ytdl_slot(attic, None, Some(&serde_json::json!({ "jobs": ["new"] }))).unwrap();
            let file: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(
                file,
                serde_json::json!({ "version": 1, "servers": { "http://attic.local:3000\n": { "jobs": ["new"] } } }),
                "{unreadable}"
            );
        }
    }

    #[test]
    fn touching_a_server_keeps_what_was_already_known() {
        let mut config = Config::default();
        touch_server(&mut config, "http://one:3000", Some("alice".into()));
        set_last_path(&mut config, "http://one:3000", "music");
        // Reconnecting without naming a user must not wipe the username.
        touch_server(&mut config, "http://one:3000", None);
        assert_eq!(config.servers[0].username.as_deref(), Some("alice"));
        assert_eq!(config.servers[0].last_path.as_deref(), Some("music"));
    }

    /// The folder a server was left in is its account's, and so are those of
    /// the servers read through it: they go where the name is another, and stay
    /// where it is the same. Another server's stays either way.
    #[test]
    fn another_account_lets_go_of_the_folders_the_last_one_was_in() {
        let left_in = |config: &Config| config.servers.iter().map(|s| s.last_path.clone()).collect::<Vec<_>>();
        let folder = || Some("music/Moon".to_string());
        let mut config = Config::default();
        config.servers.push(peer_of("http://office:3000", 3, "Desk"));
        config.servers.push(peer_of("http://attic:3000", 3, "Nas"));
        touch_server(&mut config, "http://attic:3000", Some("alice".into()));
        for server in &mut config.servers {
            server.last_path = folder();
        }
        // With a slash at its end it is the same address.
        set_username(&mut config, "http://attic:3000/", Some("alice".into()));
        assert_eq!(left_in(&config), [folder(), folder(), folder()], "the same account");
        set_username(&mut config, "http://attic:3000/", Some("bob".into()));
        assert_eq!(config.servers[0].username.as_deref(), Some("bob"));
        assert_eq!(left_in(&config), [None, folder(), None], "another one");
        // No account is another one too, and a server that is not saved none.
        config.servers[0].last_path = folder();
        set_username(&mut config, "http://attic:3000", None);
        set_username(&mut config, "http://shed:3000", Some("bob".into()));
        assert_eq!((config.servers[0].username.as_ref(), config.servers[0].last_path.as_ref()), (None, None));
        assert_eq!(config.servers.len(), 3);
    }

    #[test]
    fn tokens_are_replaced_not_stacked() {
        let mut credentials = Credentials::default();
        store_token(&mut credentials, "http://one:3000", Some("first".into()));
        store_token(&mut credentials, "http://one:3000", Some("second".into()));
        assert_eq!(credentials.tokens.len(), 1);
        assert_eq!(token_for(&credentials, "http://one:3000"), Some("second".into()));

        store_token(&mut credentials, "http://one:3000", None);
        assert!(credentials.tokens.is_empty());
    }

    #[test]
    fn a_tunnel_server_survives_a_restart() {
        // End to end for the thing that was broken: what a Quick Connect
        // session writes must be enough to reach the same server next run.
        let scratch = Scratch::new("tunnel");
        let id = "mstream+iroh://endpointabc";

        let mut config = Config::default();
        touch_server(&mut config, id, Some("alice".into()));
        set_last_path(&mut config, id, "music/Artist");
        save(&config).unwrap();

        let mut credentials = Credentials::default();
        store_token(&mut credentials, id, Some("jwt-token".into()));
        store_pairing(&mut credentials, id, Some("mstr1:thecode".into()));
        save_credentials(&credentials).unwrap();

        // Next launch: the identity is remembered, and both secrets come back
        // with it — the token to stay signed in, the code to get there at all.
        let reloaded = load().unwrap();
        assert_eq!(preferred_server(&reloaded).unwrap().url, id);
        assert_eq!(reloaded.servers[0].last_path.as_deref(), Some("music/Artist"));
        let credentials = load_credentials().unwrap();
        assert_eq!(token_for(&credentials, id), Some("jwt-token".into()));
        assert_eq!(pairing_for(&credentials, id), Some("mstr1:thecode".into()));

        // The code is a secret, so it belongs in the owner-only file and
        // nowhere near the one that's safe to sync.
        let config_text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(config_text.contains(id), "the identity itself is not secret");
        assert!(!config_text.contains("mstr1:thecode"), "but the code is");
    }

    #[test]
    fn a_pairing_code_is_replaced_not_stacked() {
        let mut credentials = Credentials::default();
        let id = "mstream+iroh://endpointabc";
        store_pairing(&mut credentials, id, Some("first".into()));
        // Re-pairing after a rotation: same server, new code, one entry.
        store_pairing(&mut credentials, id, Some("second".into()));
        assert_eq!(credentials.pairings.len(), 1);
        assert_eq!(pairing_for(&credentials, id), Some("second".into()));
        assert_eq!(pairing_for(&credentials, "mstream+iroh://other"), None);

        store_pairing(&mut credentials, id, None);
        assert!(credentials.pairings.is_empty());
    }

    /// Written over with another server's by a player of before, a code took
    /// its server's name, and its sign-in, to that one at every launch.
    #[test]
    fn a_code_filed_under_another_servers_name_is_not_read_as_its_own() {
        let [(barn_code, barn), (_, shed)] = [1, 2].map(crate::quickconnect::testing::code_for);
        let mut credentials = Credentials::default();
        store_pairing(&mut credentials, &barn, Some(barn_code.clone()));
        store_pairing(&mut credentials, &shed, Some(barn_code.clone()));
        assert_eq!(pairing_for(&credentials, &barn), Some(barn_code));
        assert_eq!(pairing_for(&credentials, &shed), None);
    }

    #[test]
    fn signing_out_keeps_the_way_back_to_a_tunnel_server() {
        // A code can only be fetched over an existing connection by an admin,
        // so dropping it on a routine sign-out could strand someone away from
        // home with no way to re-pair.
        let scratch = Scratch::new("logout-tunnel");
        let id = "mstream+iroh://endpointabc";
        let mut credentials = Credentials::default();
        store_token(&mut credentials, id, Some("jwt".into()));
        store_pairing(&mut credentials, id, Some("mstr1:thecode".into()));
        save_credentials(&credentials).unwrap();

        assert!(forget_all_tokens().unwrap());
        let after = load_credentials().unwrap();
        assert!(after.tokens.is_empty(), "the sign-in is gone");
        assert_eq!(pairing_for(&after, id), Some("mstr1:thecode".into()), "the route is not");
        drop(scratch);
    }

    #[test]
    fn signing_out_forgets_tokens_but_keeps_servers() {
        let scratch = Scratch::new("logout");
        let mut config = Config::default();
        touch_server(&mut config, "http://host:3000", Some("alice".into()));
        save(&config).unwrap();
        let mut credentials = Credentials::default();
        store_token(&mut credentials, "http://host:3000", Some("t".into()));
        save_credentials(&credentials).unwrap();

        assert!(forget_all_tokens().unwrap());
        assert!(load_credentials().unwrap().tokens.is_empty());
        assert_eq!(load().unwrap().servers.len(), 1, "the server is still known");
        assert!(!forget_all_tokens().unwrap(), "signing out twice is not an error");
        drop(scratch);
    }

    #[test]
    fn a_cache_dir_round_trips_and_stays_out_of_the_file_when_unset() {
        let scratch = Scratch::new("cache");
        save(&Config::default()).unwrap();
        let text = fs::read_to_string(scratch.dir.join(CONFIG_FILE)).unwrap();
        assert!(!text.contains("[cache]"), "an unset cache dir should not clutter the file: {text}");

        let mut config = Config::default();
        config.cache.dir = Some(PathBuf::from("D:/scratch"));
        save(&config).unwrap();
        assert_eq!(load().unwrap().cache.dir, Some(PathBuf::from("D:/scratch")));
    }

    #[test]
    fn the_spool_dir_prefers_the_env_var_then_the_config_then_the_platform() {
        // Not "spool": a Scratch name is a directory name, and engine::http's
        // spool test hard-codes mstream-player-test-spool. Sharing it meant
        // one test writing a config into the directory the other was
        // counting the files in, or removing it under a save in progress —
        // a flake in whichever of the two lost the race.
        let scratch = Scratch::new("spool-prefs");

        // Nothing configured: the platform cache dir, plus our spool folder.
        let fallback = spool_dir().expect("this machine has a home directory");
        assert!(fallback.ends_with("spool"), "{}", fallback.display());
        assert!(fallback.to_string_lossy().contains("mstream-player"));

        let mut config = Config::default();
        config.cache.dir = Some(scratch.dir.join("from-config"));
        save(&config).expect("saving into a scratch dir");
        assert_eq!(spool_dir(), Some(scratch.dir.join("from-config").join("spool")));

        // SAFETY: the Scratch guard's lock serialises env manipulation.
        unsafe { std::env::set_var("MSTREAM_PLAYER_CACHE_DIR", scratch.dir.join("from-env")) };
        let from_env = spool_dir();
        unsafe { std::env::remove_var("MSTREAM_PLAYER_CACHE_DIR") };
        assert_eq!(from_env, Some(scratch.dir.join("from-env").join("spool")));
    }

    #[test]
    fn a_test_outside_a_scratch_never_reaches_the_real_folder() {
        let _scratch = Scratch::new("no-real-folder");
        // SAFETY: the Scratch guard's lock serialises env manipulation.
        unsafe { std::env::remove_var("MSTREAM_PLAYER_CONFIG_DIR") };
        let dir = config_dir().expect("a test build always has one");
        let this_run = format!("mstream-player-tests-{}", std::process::id());
        assert!(dir.starts_with(std::env::temp_dir().join(this_run)), "{}", dir.display());
    }

    /// What a test saved outside a Scratch went into the folder of whichever
    /// held one just then.
    #[test]
    fn a_test_outside_a_scratch_leaves_the_folder_of_another_alone() {
        let scratch = Scratch::new("anothers");
        let saved_by = |thread: std::thread::Builder| {
            let saves = || save(&Config::default()).and_then(|()| config_path());
            thread.spawn(saves).unwrap().join().unwrap().expect("it saves")
        };
        let a_test = |name: &str| std::thread::Builder::new().name(format!("gui::tests::{name}"));
        let (one, other) = (saved_by(a_test("one")), saved_by(a_test("other")));
        let mine = scratch.dir.join(CONFIG_FILE);
        assert!(!mine.exists(), "nothing of theirs is here");
        assert_ne!(one, other, "each has a folder to itself");
        assert!(!one.parent().unwrap().exists(), "and it is gone with the test");
        assert_eq!(saved_by(std::thread::Builder::new()), mine, "a thread that this one starts saves here");
        assert!(mine.exists());
    }

    #[test]
    fn a_leading_tilde_means_home() {
        let home = Some(PathBuf::from("/home/paul"));
        assert_eq!(expand_home_from("~/x".into(), home.clone()), PathBuf::from("/home/paul/x"));
        assert_eq!(expand_home_from("~".into(), home.clone()), PathBuf::from("/home/paul"));
        assert_eq!(expand_home_from(r"~\x".into(), home.clone()), PathBuf::from("/home/paul/x"));
        assert_eq!(expand_home_from("/abs".into(), home.clone()), PathBuf::from("/abs"));
        assert_eq!(expand_home_from("not~/x".into(), home.clone()), PathBuf::from("not~/x"));
        assert_eq!(expand_home_from("~/x".into(), None), PathBuf::from("~/x"));
    }

    #[test]
    fn an_old_session_file_is_folded_in_once() {
        let scratch = Scratch::new("migrate");
        fs::write(
            scratch.dir.join(LEGACY_SESSION_FILE),
            r#"{"server":"http://old:3000","username":"bob","token":"legacy-token"}"#,
        )
        .unwrap();

        let config = load().unwrap();
        assert_eq!(config.servers[0].url, "http://old:3000");
        assert_eq!(config.servers[0].username.as_deref(), Some("bob"));
        assert_eq!(
            token_for(&load_credentials().unwrap(), "http://old:3000"),
            Some("legacy-token".into())
        );
        // Moved aside, so the import can't run again and undo later changes.
        assert!(!scratch.dir.join(LEGACY_SESSION_FILE).exists());
    }
}
