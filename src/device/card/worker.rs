//! The transfer worker (the MP3 Player contract's clauses 5, 25, 44–63;
//! the transfer plan's part B4): the cards in this computer's readers, as
//! the MP3 Player tab draws them, and the one sync that runs at a time.
//!
//! It is the GUI's, not the tab's (clause 55): started once, at launch, it
//! outlives the tab and its page, so leaving the tab, another screen or the
//! mini player never stops a sync. The page borrows its channels each visit
//! ([`Link`], and the GUI's fold of its reports, [`Fold`]); the command
//! line runs the same jobs without it.
//!
//! **What it does** (the desk worker's pattern: whole cards out, commands
//! in):
//! - **Watches the readers every 2 s** ([`Volumes::find`], part A7's rule).
//!   A card put in is read with nothing written — its root, `state.json`,
//!   `device.txt`, `/music` in numbers — and its server asked once what a
//!   sync would do (a dry run: one manifest request, a 304 when nothing
//!   changed). A volume the player can't use is listed with why (clause
//!   63); the computer's own disks and fixed disks never are.
//! - **Runs one sync at a time** (clause 56): another card's Sync waits its
//!   turn. The run is the sync module's; this worker gives it the card, the
//!   card's own server (clause 3a: the saved sign-in whose URL key the card
//!   names, never necessarily the session's), the answers to its gates, and
//!   the listener's stop ([`sync::Ask::stop`]), and tells its progress.
//! - **Set-up, the settings, the plays, eject and hide**, each a job of its
//!   own on the card, one job a card at a time.
//!
//! **What it never does:** write a card the drive-safety rule refused, hold
//! a serial port (the boards are the desk's), or decide for the listener:
//! a gate's answer comes in with the command that asks for the sync.

use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::budget::{Budget, DEFAULT_MB, MB, PeerKey};
use super::cards::Cards;
use super::contract::container;
use super::contract::device_txt::DeviceTxt;
use super::contract::server::server_url_key;
use super::engine::{Answers, Env, Event as RunEvent, Expect, Guard, Removal, Stop, serial_read};
use super::history::{self, Tally};
use super::plan::{Fit, Hidden};
use super::setup;
use super::state::{self, Convert, State};
use super::sync::{self, Federation, PeerStatus};
use super::volume::{self, CardWrite, Found, Mounted, Music, Refusal, Space};
use crate::api::Client;
use crate::api::urls::{TransferBitrate, TransferCodec};

/// How often the readers are looked at (clause 30).
pub(crate) const EVERY: Duration = Duration::from_secs(2);
/// A run's progress is told at most this often.
const TELL_EVERY: Duration = Duration::from_millis(200);
/// A server that didn't answer is asked again after 1 min, doubling to 30
/// (clause 52).
const RETRY_FIRST: u64 = 60;
const RETRY_MOST: u64 = 30 * 60;
/// The removals a gate names before "and N more" (clause 58).
pub(crate) const GATE_PATHS: usize = 5;
/// More removals than this ask first (clause 58).
pub(crate) const GATE_MORE_THAN: usize = 50;
/// A sync through Quick Connect's relay past this many bytes says so first
/// (clause 58).
pub(crate) const RELAY_WARN: u64 = 1_000_000_000;

// ── What the worker is given ────────────────────────────────────────────────

/// A server saved on this computer, as the GUI reaches it now (clause 3a):
/// what a card's sync and its look are made with. No card ever holds any
/// of it but the nickname and the URL key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ServerLink {
    /// The config's key for it: its URL, or a tunnel's id.
    pub(crate) id: String,
    /// As this terminal shows it ("Home").
    pub(crate) name: String,
    /// The base its requests go to, or why it can't be reached now.
    pub(crate) base: Result<String, String>,
    pub(crate) token: Option<String>,
    pub(crate) self_signed: bool,
    /// Over a tunnel's bridge: its loopback token.
    pub(crate) local_token: Option<String>,
    /// Reached through Quick Connect's relay, not directly (clause 58).
    pub(crate) relay: bool,
    /// The GUI's session is on it: a new card takes it (clause 3a).
    pub(crate) session: bool,
}

impl Default for ServerLink {
    fn default() -> ServerLink {
        ServerLink {
            id: String::new(),
            name: String::new(),
            base: Err(String::new()),
            token: None,
            self_signed: false,
            local_token: None,
            relay: false,
            session: false,
        }
    }
}

impl ServerLink {
    /// A client for it, as the GUI's pages build one.
    pub(crate) fn client(&self) -> Result<Client, String> {
        let base = self.base.clone()?;
        let client = Client::new_with(&base, self.self_signed).map_err(|e| e.to_string())?;
        Ok(client.with_token(self.token.clone()).with_local_token(self.local_token.clone()))
    }

    /// The URL key a sync of it stores on a card: of the address it reads
    /// the server at, as [`sync::sync`] computes it.
    pub(crate) fn url_key(&self) -> Option<u64> {
        self.client().ok().map(|c| server_url_key(&c.server()))
    }

    /// Every key a card may name it by: the address it is read at, and its
    /// saved URL or tunnel id.
    fn keys(&self) -> Vec<u64> {
        let mut keys: Vec<u64> = self.url_key().into_iter().collect();
        keys.extend(self.saved_key().filter(|k| !keys.contains(k)));
        keys
    }

    /// The key of what this computer saved it as, its URL or its tunnel's
    /// id, when that is not the address it is read at: a server reached over
    /// Quick Connect's bridge is read at a loopback address whose port is
    /// new each session, and only its tunnel id stays. A sync and the
    /// settings confirm it into the card's source, so the next session's
    /// address is the same server's (2.11's key rule).
    pub(crate) fn saved_key(&self) -> Option<u64> {
        let key = server_url_key(&self.id);
        (self.id.contains("://") && key != 0 && Some(key) != self.url_key()).then_some(key)
    }

    /// The local-disk source's condition: a loopback address, directly.
    fn reached(&self) -> super::source::local::Reached {
        use super::source::local::Reached;
        if self.local_token.is_some() {
            return Reached::Elsewhere;
        }
        let Ok(base) = &self.base else { return Reached::Elsewhere };
        let Ok(url) = url::Url::parse(base) else { return Reached::Elsewhere };
        let loopback = match url.host() {
            Some(url::Host::Domain(name)) => {
                let name = name.trim_end_matches('.').to_ascii_lowercase();
                name == "localhost" || name.ends_with(".localhost")
            }
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        };
        if loopback { Reached::Loopback } else { Reached::Elsewhere }
    }
}

/// The volumes the worker looks at and opens: the OS's ([`System`]), or a
/// test's.
pub(crate) trait Volumes: Send + Sync {
    fn find(&self) -> io::Result<Vec<Found>>;
    /// The volume `found` names as it is now, looked at again: accepted, at
    /// the same place, with the same serial (its free space, its refusals
    /// as they are now); None when the card isn't that one any more. One
    /// listed with no serial is the one listed there with a serial now
    /// when the listing still says the card it was ([`listed_alike`]), as
    /// the worker re-keys its slot ([`Event::Rekeyed`]); the job's session
    /// checks its root's card id.
    fn again(&self, found: &Found) -> Option<Found> {
        let now = self.find().ok()?;
        let late = |f: &Found| found.volume.serial.is_none() && listed_alike(&found.volume, &f.volume);
        let same = |f: &Found| same_volume(f, found) || late(f);
        now.into_iter().find(|f| f.volume.path == found.volume.path && same(f) && f.accepted())
    }
    /// The card of an accepted volume, `found` as [`Volumes::again`] gave
    /// it just now (one look at the volumes a job, not two); None for a
    /// refused one, or one whose path reaches another card now.
    fn open(&self, found: &Found) -> Option<Box<dyn CardWrite>>;
    /// The card `found` names, opened as it is now, and as it was listed for
    /// that: what a job does first. Where its serial comes between the look
    /// and the opening, the listing without one names no card any more, so
    /// one that had none is looked at once more.
    fn open_now(&self, found: &Found) -> Option<(Box<dyn CardWrite>, Found)> {
        let look = || {
            let now = self.again(found)?;
            self.open(&now).map(|card| (card, now))
        };
        look().or_else(|| if found.volume.serial.is_none() { look() } else { None })
    }
    fn eject(&self, found: &Found) -> Result<(), String>;
}

/// What the jobs keep on this computer: `cards.json`, the plays' outbox,
/// the peers' budget, each session's clock and ids.
pub(crate) trait Home: Send + Sync {
    fn cards(&self) -> Cards;
    /// `cards.json` changed by `change` alone, made to what it holds now
    /// ([`Cards::update`]): never a copy read before written back whole.
    fn update_cards(&self, change: &mut dyn FnMut(&mut Cards)) -> Result<(), String>;
    fn plays(&self) -> Rc<dyn history::Store>;
    fn federation(&self, cards: Vec<PathBuf>) -> Result<Federation, String>;
    fn envs(&self) -> Box<dyn FnMut() -> Env>;
    /// Unix seconds now.
    fn now(&self) -> u64;
}

/// This computer's volumes.
pub(crate) struct System;

impl Volumes for System {
    fn find(&self) -> io::Result<Vec<Found>> {
        volume::find()
    }

    fn open(&self, found: &Found) -> Option<Box<dyn CardWrite>> {
        // `found` is as `again` listed it just now: another card swapped in
        // at that path since the slot was made is never opened as this one.
        let mounted = Mounted::of(found)?;
        // And what its path reaches now is that card: on Linux a mount
        // stacked over its folder since would take the writes.
        if let Ok(Some(serial)) = mounted.serial()
            && Some(serial) != found.volume.serial
        {
            return None;
        }
        Some(Box::new(mounted) as Box<dyn CardWrite>)
    }

    fn eject(&self, found: &Found) -> Result<(), String> {
        volume::eject::eject(found)
    }
}

/// This computer's files, beside the player's config.
pub(crate) struct ConfigHome;

impl Home for ConfigHome {
    fn cards(&self) -> Cards {
        Cards::load()
    }

    fn update_cards(&self, change: &mut dyn FnMut(&mut Cards)) -> Result<(), String> {
        Cards::update(change)
    }

    fn plays(&self) -> Rc<dyn history::Store> {
        Rc::new(history::ConfigStore)
    }

    fn federation(&self, cards: Vec<PathBuf>) -> Result<Federation, String> {
        Federation::system(cards)
    }

    fn envs(&self) -> Box<dyn FnMut() -> Env> {
        Box::new(Env::system)
    }

    fn now(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
}

/// What the worker runs on.
pub(crate) struct Setup {
    pub(crate) volumes: Arc<dyn Volumes>,
    pub(crate) home: Arc<dyn Home>,
    /// How often the readers are looked at.
    pub(crate) every: Duration,
}

impl Setup {
    /// This computer's.
    pub(crate) fn system() -> Setup {
        Setup { volumes: Arc::new(System), home: Arc::new(ConfigHome), every: EVERY }
    }
}

// ── What the listener asks ──────────────────────────────────────────────────

/// A card's settings as the Settings sheet or the command line chose them
/// (clauses 47–50, 65): what Set up and Apply write to `state.json`, and
/// what a fit is worked out for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Want {
    pub(crate) name: String,
    /// The saved server it is filled from, by the config's key; None: the
    /// card's own, or no server at all yet (clause 3a).
    pub(crate) server: Option<String>,
    /// The server's libraries; None: as the card has them.
    pub(crate) libraries: Option<Vec<String>>,
    /// Each peer's libraries, by its id on the server.
    pub(crate) peers: Vec<(u32, Vec<String>)>,
    pub(crate) convert: Convert,
    pub(crate) codec: TransferCodec,
    pub(crate) bitrate: TransferBitrate,
    pub(crate) removal: Removal,
    pub(crate) covers: bool,
    pub(crate) auto_dj: bool,
    pub(crate) for_someone_else: bool,
    /// MiB a day per peer, kept on this computer; None: as it is.
    pub(crate) budget_mb: Option<u64>,
}

impl Want {
    /// The settings a card has now, as the sheet opens on them.
    pub(crate) fn of(facts: &Facts, server: Option<&ServerLink>) -> Want {
        let settings = facts.state.as_ref().map(|s| s.settings.clone()).unwrap_or_default();
        let sources = &settings.sources;
        let source = facts.server.and_then(|key| sources.iter().find(|s| s.url_key == key));
        let source = source.or_else(|| settings.sources.first());
        let libraries = source.map(|s| s.libraries.clone()).filter(|l| !l.is_empty());
        let c = settings.conversion;
        Want {
            name: facts.state.as_ref().map(|s| s.label.clone()).unwrap_or_default(),
            server: server.map(|s| s.id.clone()),
            libraries,
            peers: settings.peers.iter().map(|p| (p.peer_id, p.libraries.clone())).collect(),
            convert: c.convert,
            codec: c.codec,
            bitrate: c.bitrate,
            removal: settings.removal,
            covers: settings.covers,
            auto_dj: settings.auto_dj,
            for_someone_else: settings.for_someone_else,
            budget_mb: None,
        }
    }

    /// The sync's settings changes for this choice.
    fn change(&self, nickname: Option<&str>) -> sync::Change {
        sync::Change {
            layout: None,
            convert: Some(self.convert),
            codec: Some(self.codec),
            bitrate: Some(self.bitrate),
            covers: Some(self.covers),
            auto_dj: Some(self.auto_dj),
            for_someone_else: Some(self.for_someone_else),
            removal: Some(self.removal),
            nickname: nickname.map(str::to_string),
        }
    }
}

/// The answers a sync is asked with: the gates' (clause 58).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Allow {
    pub(crate) answers: Answers,
    /// The card's server becomes this one's (the another-server gate).
    pub(crate) take_over: bool,
    /// Peers whose bytes may come through their parent's proxy.
    pub(crate) proxy_copies: Vec<u32>,
    /// Peers left out of this sync (the proxy gate's no).
    pub(crate) leave_out: Vec<u32>,
}

/// What the page asks of the worker.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cmd {
    /// The servers saved on this computer, as the GUI reaches them now.
    Servers(Vec<ServerLink>),
    /// Read the card again and ask its server again (*Try now*).
    Look { key: String },
    /// A sync's plan for the sheet's settings, written nowhere: the fit
    /// line (clause 49). `seq` names the answer.
    Fit { key: String, want: Box<Want>, seq: u64 },
    /// Set the card up with these settings (clause 50).
    SetUp { key: String, want: Box<Want> },
    /// Write the card's settings, and nothing else (clause 48's Apply).
    Apply { key: String, want: Box<Want> },
    /// Sync, past these gates (clause 51); after the running one, if one
    /// runs (clause 56).
    Sync { key: String, allow: Box<Allow> },
    /// A sync waiting its turn is forgotten (*Don't wait*).
    DontWait { key: String },
    /// Stop at the next save (clause 52).
    Stop { key: String },
    /// A pause given up (*Stop for now*).
    StopPause { key: String },
    /// Post the card's plays, without a sync (clause 61).
    Plays { key: String },
    /// Ask the OS to let the card go (clause 54).
    Eject { key: String },
    /// Keep a volume off the row (clause 63), and show them all again.
    Hide { key: String },
    ShowHidden,
    /// A copied card takes an identity of its own.
    NewIdentity { key: String },
    /// A card taken out during its sync is forgotten here (clause 53).
    GiveUp { key: String },
    /// The gate the last sync stopped for is put away unanswered.
    Dismiss { key: String },
    /// The proxy gate's no (clause 58): the peer stays out of this card's
    /// syncs here, and is never asked about again.
    LeaveOut { key: String, peer: u32 },
    /// Stop the run at its next save and end once nothing runs.
    Quit,
}

impl Cmd {
    /// The card it is for, by the key it was sent under.
    fn key_mut(&mut self) -> Option<&mut String> {
        match self {
            Cmd::Servers(_) | Cmd::ShowHidden | Cmd::Quit => None,
            Cmd::Look { key }
            | Cmd::Fit { key, .. }
            | Cmd::SetUp { key, .. }
            | Cmd::Apply { key, .. }
            | Cmd::Sync { key, .. }
            | Cmd::DontWait { key }
            | Cmd::Stop { key }
            | Cmd::StopPause { key }
            | Cmd::Plays { key }
            | Cmd::Eject { key }
            | Cmd::Hide { key }
            | Cmd::NewIdentity { key }
            | Cmd::GiveUp { key }
            | Cmd::Dismiss { key }
            | Cmd::LeaveOut { key, .. } => Some(key),
        }
    }
}

// ── What it says ────────────────────────────────────────────────────────────

/// A card's identity, settings and contents as read from it (part A7's
/// inspection), with nothing written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Facts {
    /// Its own `state.json` (its card id the root's), when it has one.
    pub(crate) state: Option<State>,
    /// The root: its card id, generation and commit, and when it was made.
    pub(crate) root: Option<(u64, u32, u64)>,
    pub(crate) committed: Option<u64>,
    /// Files its ledger lists: the tracks the transfer put there.
    pub(crate) tracks: usize,
    /// Its tracks by library, from the ledger's server paths.
    pub(crate) by_library: Vec<(String, usize)>,
    /// Files of a newer format: read, never written (clause 45).
    pub(crate) newer: Vec<String>,
    /// The highest card format major among them, where a contract file's
    /// header says it (a private file or a plan's step says none).
    pub(crate) newer_major: Option<u16>,
    /// A rename may have been cut: a disk check first.
    pub(crate) check: bool,
    /// A cut run's plan is on it, for the next sync to take up.
    pub(crate) pending: bool,
    pub(crate) music: Music,
    pub(crate) device: DeviceTxt,
    /// Its server: the key the root names it by, else its settings'.
    pub(crate) server: Option<u64>,
    /// The server's nickname as the card keeps it.
    pub(crate) nickname: String,
    /// A copy of another card (2.10): the same id on another volume.
    pub(crate) copied: bool,
    /// Its multi-card set: its place, and how many cards.
    pub(crate) set: Option<(usize, usize)>,
    /// The software that made its last commit (`mstream-terminal 0.13.0`).
    pub(crate) producer: String,
}

impl Default for Facts {
    fn default() -> Facts {
        Facts {
            state: None,
            root: None,
            committed: None,
            tracks: 0,
            by_library: Vec::new(),
            newer: Vec::new(),
            newer_major: None,
            check: false,
            pending: false,
            music: Music::default(),
            device: DeviceTxt::read(None),
            server: None,
            nickname: String::new(),
            copied: false,
            set: None,
            producer: String::new(),
        }
    }
}

impl Facts {
    /// Set up by the transfer: a root, and a state file of its own.
    pub(crate) fn set_up(&self) -> bool {
        self.root.is_some() && self.state.is_some()
    }

    /// The card's name: its state file's label.
    pub(crate) fn name(&self) -> Option<&str> {
        self.state.as_ref().map(|s| s.label.as_str()).filter(|l| !l.is_empty())
    }

    /// The libraries it holds of its server, as its settings select them.
    pub(crate) fn libraries(&self) -> Vec<String> {
        let Some(state) = &self.state else { return Vec::new() };
        let sources = &state.settings.sources;
        let source = self.server.and_then(|k| sources.iter().find(|s| s.url_key == k));
        source.or_else(|| sources.first()).map(|s| s.libraries.clone()).unwrap_or_default()
    }
}

/// How far the card has been read.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Read {
    /// Being read (`…` on its tab).
    Reading,
    Read(Box<Facts>),
    /// It didn't read: the OS's words.
    Failed(String),
    /// A volume the drive-safety rule refused, listed with why: never read.
    Refused,
}

/// Where a card's server stands for this computer (clause 3a).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Server {
    /// A saved server answers its key.
    Saved(ServerLink),
    /// No saved server has its key: the card says so (its nickname kept).
    Unknown(String),
    /// A new card takes the session's server, or the first saved; none:
    /// no server saved on this computer at all.
    New(Option<ServerLink>),
}

impl Server {
    pub(crate) fn link(&self) -> Option<&ServerLink> {
        match self {
            Server::Saved(link) | Server::New(Some(link)) => Some(link),
            _ => None,
        }
    }
}

/// What the next sync would do, from the server's last answer (clauses 44
/// and 46): never claimed fresher than that answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Next {
    /// Not asked: not set up, or no server to ask.
    #[default]
    Unasked,
    Asking,
    /// The plan as a dry run made it, `asked` then (Unix seconds).
    Plan(Box<Planned>),
    /// The server didn't answer.
    Unreached { asked: u64, why: String },
    /// The saved sign-in was refused. `plays`: the card's plays that wait
    /// for that server, counted off the card and this computer's outbox
    /// alone, since the server was asked nothing.
    SignIn { plays: usize },
    /// What a sync won't do yet, in the sync's words.
    Refused(String),
}

/// A dry run's plan, as the Card view counts it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Planned {
    pub(crate) asked: u64,
    /// Files to fetch, and their bytes; conversions among them.
    pub(crate) new: usize,
    pub(crate) bytes: u64,
    pub(crate) conversions: usize,
    /// Every path a sync would remove.
    pub(crate) removals: Vec<String>,
    /// Plays waiting for this server.
    pub(crate) plays: usize,
    pub(crate) tally: Option<Tally>,
    pub(crate) fit: Option<Fit>,
    /// The card has no waveform file its player would read, and the server
    /// may have the peaks: something waits though the music is in step.
    pub(crate) waves_missing: bool,
    pub(crate) guards: Vec<Guard>,
    /// The stronger removals guard's paths' libraries, in its order, from
    /// the card's ledger: what that gate counts by (clause 58).
    pub(crate) removal_libs: Vec<String>,
    /// The server's list stood (a 304): unchanged since its last whole read.
    pub(crate) unchanged: bool,
    /// Every library the account sees, and the listed ones' files and bytes.
    pub(crate) offered: Vec<String>,
    pub(crate) totals: Vec<(String, usize, u64)>,
    /// The peers the card names that only a parent's proxy reaches (clause
    /// 58's proxy gate), by id.
    pub(crate) ask_proxy: Vec<u32>,
    /// The files left out that no server serves, its peers' with its own:
    /// none of the plan's, said beside it once.
    pub(crate) hidden: Hidden,
}

/// A sync under way, as its progress says it (clause 51).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Run {
    pub(crate) phase: Phase,
    /// The plan's files and bytes, once made.
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    pub(crate) done_files: usize,
    pub(crate) done_bytes: u64,
    /// The file being fetched, as the card will name it.
    pub(crate) now: Option<String>,
    /// Bytes a second, once known.
    pub(crate) rate: Option<f64>,
    /// When the last commit was made (Unix seconds).
    pub(crate) saved: Option<u64>,
    /// *Stop at the next save* was asked.
    pub(crate) stopping: bool,
    /// Files skipped so far.
    pub(crate) skipped: usize,
    /// When it started (Unix seconds).
    pub(crate) started: u64,
    /// The waveforms the server has answered for, of those asked (clause 51a).
    pub(crate) waves: (usize, usize),
}

impl Run {
    /// How far the server's answers for the waveforms have come.
    pub(crate) fn waves_percent(&self) -> u8 {
        let (done, of) = self.waves;
        (done.min(of) * 100).checked_div(of).unwrap_or(0) as u8
    }
}

/// A sync's phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Waiting its turn behind another card's (clause 56).
    Waiting,
    /// Asking the server, listing its libraries.
    #[default]
    Listing,
    /// Working out what changes.
    Planning,
    /// Copying: the bar.
    Copying,
    /// The card's index, covers and Auto DJ.
    Index,
    /// Asking the server for the tracks' waveforms, for the card's index of
    /// them: at the final commit, after the rest of it.
    Waves,
    Verifying,
}

/// A sync that waits by itself (clause 52): the run parked, to be taken up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pause {
    /// A peer's day is spent: goes on after `until` (Unix seconds); the
    /// days its files take at this pace, and its day's budget in MiB.
    Budget { until: u64, peer: String, days: u64, mb: u64 },
    /// The server didn't answer: asked again at `until`, the `tries`th time.
    Server { until: u64, tries: u32 },
    /// The sign-in was refused: Sign in ▸.
    SignIn,
}

/// What the last sync of the card came to, this session (clauses 53, 54).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ended {
    /// Done and verified: Eject ▸.
    Done { tracks: usize, took: u64, skipped: Vec<(String, String)>, plays: usize },
    /// Stopped at a save, the plan on the card: `at` of `of`.
    Stopped { at: usize, of: usize },
    Paused { pause: Pause, at: usize, of: usize, bytes: (u64, u64) },
    /// The card filled up: stopped at the last save.
    Full { at: usize, of: usize },
    /// Write-protected mid-run.
    Locked { at: usize, of: usize },
    /// Taken out: put it back to go on.
    Out { at: usize, of: usize },
    /// Another card is in the reader now.
    OtherCard,
    /// The plan doesn't fit, or passes the track cap.
    Fit(Fit),
    /// A refused source, its peer's id and why.
    Refused { peer: u32, why: String },
    /// Anything else, in the run's own words.
    Failed(String),
}

/// A sync's question, from a plan's guards (clause 58).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    /// More than 50 removals: their count, the first paths.
    Removals { n: usize, first: Vec<String> },
    /// More than half the ledger: the count, and each library's.
    Half { n: usize, total: usize, by_library: Vec<(String, usize, usize)> },
    /// Files the listener has that the server also has.
    Adopt { n: usize, all: usize },
    /// The card's server would change. `plays`: the card's plays that wait
    /// on this computer for a server other than the one the run read, the
    /// one the card leaves.
    Server { rows: usize, plays: usize },
    /// A peer reachable only through its parent's proxy.
    Proxy { peer: u32 },
    /// A disk check first: Check again ▸ answers it.
    DiskCheck,
}

/// A card as the worker knows it now: what the page draws.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CardView {
    pub(crate) key: String,
    pub(crate) found: Found,
    pub(crate) read: Read,
    pub(crate) server: Server,
    pub(crate) next: Next,
    pub(crate) run: Option<Run>,
    /// What the last sync stopped to ask.
    pub(crate) gate: Option<Vec<Gate>>,
    pub(crate) ended: Option<Ended>,
    /// Taken out during its sync: kept, marked `out` (clause 53).
    pub(crate) out: bool,
    /// A job on it other than a sync: set-up, settings, plays, eject.
    pub(crate) busy: Option<Job>,
    /// The sheet's fit, by its request's seq.
    pub(crate) fit: Option<(u64, Next)>,
    /// The listener chose another server in its settings: the next sync
    /// takes it over (the another-server gate's yes, which wrote them).
    pub(crate) take_over: bool,
}

/// A job other than a sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Job {
    Look,
    SetUp,
    Apply,
    Plays,
    Eject,
}

impl CardView {
    fn new(found: Found) -> CardView {
        let read = if found.accepted() { Read::Reading } else { Read::Refused };
        CardView {
            key: key_of(&found),
            found,
            read,
            server: Server::New(None),
            next: Next::Unasked,
            run: None,
            gate: None,
            ended: None,
            out: false,
            busy: None,
            fit: None,
            take_over: false,
        }
    }

    /// The facts read off it, once read.
    pub(crate) fn facts(&self) -> Option<&Facts> {
        match &self.read {
            Read::Read(facts) => Some(facts),
            _ => None,
        }
    }

    /// The card's name for a tab or a sentence: its label, else the
    /// volume's, else none.
    pub(crate) fn name(&self) -> Option<String> {
        let own = self.facts().and_then(Facts::name).map(str::to_string);
        own.or_else(|| Some(self.found.volume.label.trim().to_string()).filter(|l| !l.is_empty()))
    }

    /// Where it is mounted, short: `E:` on Windows, the mount's last part
    /// elsewhere.
    pub(crate) fn drive(&self) -> String {
        drive_of(&self.found)
    }

    /// Its sync's percentage of the plan's bytes, while one runs.
    pub(crate) fn percent(&self) -> Option<u8> {
        let run = self.run.as_ref().filter(|r| r.phase != Phase::Waiting)?;
        if run.bytes == 0 {
            // A run that copies nothing: the waveforms it asks for are all
            // there is to count, and it never says 100 ahead of them.
            return Some(match run.phase {
                Phase::Index if run.files == 0 => 0,
                Phase::Waves if run.files == 0 => run.waves_percent(),
                phase if phase >= Phase::Index => 100,
                _ => 0,
            });
        }
        Some(((run.done_bytes.min(run.bytes) * 100) / run.bytes) as u8)
    }

    /// A sync runs on it (not one waiting its turn).
    pub(crate) fn syncing(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.phase != Phase::Waiting)
    }

    /// Paused by itself, waiting to go on.
    pub(crate) fn paused(&self) -> Option<&Pause> {
        match &self.ended {
            Some(Ended::Paused { pause, .. }) => Some(pause),
            _ => None,
        }
    }
}

impl PartialOrd for Phase {
    fn partial_cmp(&self, other: &Phase) -> Option<std::cmp::Ordering> {
        let rank = |p: &Phase| *p as u8;
        rank(self).partial_cmp(&rank(other))
    }
}

/// A line of a card's log, in Details (clause 44): what happened, the
/// page's to word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LogItem {
    /// Read when put in: its name, revision and tracks.
    PutIn { card: String, revision: u32, tracks: usize },
    /// Its play log read: new plays, and those to send.
    Plays { new: usize, send: usize },
    /// Its server asked: new, removed, and whether its list stood.
    Asked { server: String, new: usize, removed: usize, unchanged: bool },
    /// A file the listener changed was kept; the server's copy beside it.
    KeptYours { file: String, server: String, copy: String },
    /// A file skipped, and why.
    Skipped { path: String, why: String },
    /// The files left out of a listing that no server serves, and where:
    /// one item for them all, beside its asked.
    Hidden(Hidden),
    /// Anything else, in the run's own words.
    Said(String),
}

/// A passing line on the busy row (clauses 29, 54).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Note {
    PutIn { drive: String },
    /// Read: what the next sync would do.
    Read { key: String },
    Out { drive: String, card: String },
    OutRun { drive: String, card: String, at: usize, of: usize },
    Synced { card: String, took: u64, tracks: usize },
    Ejected { card: String },
    EjectFailed { card: String, why: String },
    PlaysSent { n: usize, server: String },
    /// *Send the plays* on a card for someone else: none is sent (clause
    /// 61).
    PlaysGift,
    /// The settings were written but for the card's libraries, its server
    /// and its peers: no server saved here answers the card, and those are
    /// kept by a server's key.
    NotSaved { card: String },
    /// A job or a sync that broke ([`BROKE`]), or the OS's words.
    Failed { why: String },
}

/// What the worker tells.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
    /// The readers looked at; `failed`: the volumes couldn't be listed.
    Watched { failed: Option<String> },
    /// A card, whole.
    Card(Box<CardView>),
    /// A card's run's progress alone.
    Progress { key: String, run: Run },
    Gone { key: String },
    /// A card listed first with no serial (its key a path alone) whose
    /// serial the OS lists now: the same slot under its key with the
    /// serial (its sync, its sheet and its gate follow it).
    Rekeyed { from: String, to: String },
    Log { key: String, item: LogItem },
    Note(Note),
    /// Nothing runs: a quit may end.
    Idle,
}

/// A card's key: where it is mounted, and its serial. A slot is one card,
/// never merely a reader: another card in that reader is its own subject
/// (clause 53), with a key of its own, so nothing asked of a card taken out
/// (a command from its tab, a late answer of its job) ever lands on the one
/// put in after it. One the OS lists before its serial has its path alone
/// until that comes ([`Event::Rekeyed`]), as the next such card there will:
/// what a job read of either is told apart by its slot ([`SlotKey`]), and
/// who sends a command minds whose key the path is by then
/// ([`Event::Gone`]).
pub(crate) fn key_of(found: &Found) -> String {
    let path = found.volume.path.display().to_string();
    match &found.volume.serial {
        Some(serial) => format!("{path}#{serial}"),
        None => path,
    }
}

/// `key` as it is now, after the renames `rekeyed` (from, to) made.
fn rekeyed(rekeyed: &[(String, String)], key: &str) -> String {
    let mut key = key.to_string();
    // Each rename is followed once at most: a chain is as long as the list.
    for _ in 0..rekeyed.len() {
        match rekeyed.iter().find(|(from, _)| *from == key) {
            Some((_, to)) => key = to.clone(),
            None => break,
        }
    }
    key
}

/// `E:` on Windows; the mount point's last part elsewhere.
pub(crate) fn drive_of(found: &Found) -> String {
    let path = found.volume.path.to_string_lossy().to_string();
    let trimmed = path.trim_end_matches(['\\', '/']);
    if cfg!(windows) || (trimmed.len() == 2 && trimmed.ends_with(':')) {
        return trimmed.to_string();
    }
    trimmed.rsplit('/').find(|p| !p.is_empty()).unwrap_or(trimmed).to_string()
}

/// A removable volume worth listing (clause 63): every accepted card, and a
/// refused one only where it is card-shaped — never a system disk or a
/// fixed one.
pub(crate) fn listed(found: &Found) -> bool {
    !found.refusals.iter().any(|r| matches!(r, Refusal::System(_) | Refusal::Fixed))
}

// ── The link and the fold ───────────────────────────────────────────────────

/// A slot's key, shared with what runs on its card: the answer of a job or
/// a sync is heard under the key the card has by then, the one with its
/// serial once that came ([`Event::Rekeyed`]). The key it was begun under
/// may be another card's by then: the next one listed in that reader
/// before its serial.
#[derive(Clone)]
pub(crate) struct SlotKey(Arc<Mutex<String>>);

impl SlotKey {
    fn new(key: &str) -> SlotKey {
        SlotKey(Arc::new(Mutex::new(key.to_string())))
    }

    fn held(&self) -> MutexGuard<'_, String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The key as it is now.
    fn now(&self) -> String {
        self.held().clone()
    }

    fn is(&self, key: &str) -> bool {
        *self.held() == key
    }

    /// Both are one slot's, not merely two that read the same.
    fn same(&self, other: &SlotKey) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn set(&self, key: &str) {
        *self.held() = key.to_string();
    }
}

/// The worker's inbox: the page's commands, and its jobs' reports.
pub(crate) enum In {
    Cmd(Cmd),
    Job(SlotKey, JobDone),
    RunEvent(SlotKey, RunEvent),
}

/// The page's way to the worker: a clone of its inbox's sender.
#[derive(Clone)]
pub(crate) struct Link {
    tx: Sender<In>,
}

impl Link {
    /// False when the worker is gone.
    pub(crate) fn send(&self, cmd: Cmd) -> bool {
        self.tx.send(In::Cmd(cmd)).is_ok()
    }

    /// A link whose far end the caller holds (the tests').
    pub(crate) fn pair() -> (Link, Receiver<In>) {
        let (tx, rx) = channel();
        (Link { tx }, rx)
    }
}

/// The commands sent down a test's link.
pub(crate) fn sent(rx: &Receiver<In>) -> Vec<Cmd> {
    rx.try_iter()
        .filter_map(|i| match i {
            In::Cmd(cmd) => Some(cmd),
            _ => None,
        })
        .collect()
}

/// The worker's reports folded: what the GUI's top bar and the page read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fold {
    /// Every card, by drive.
    pub(crate) cards: Vec<CardView>,
    /// The readers were looked at once at least.
    pub(crate) watched: bool,
    /// The volumes couldn't be listed: why.
    pub(crate) failed: Option<String>,
    /// Busy-line notes and log lines not yet taken by a page.
    pub(crate) notes: Vec<Note>,
    pub(crate) logs: Vec<(String, LogItem)>,
    /// The worker said nothing runs.
    pub(crate) idle: bool,
    /// The servers saved on this computer, as the worker was last told
    /// them: the Settings sheet's From (clause 48).
    pub(crate) servers: Vec<ServerLink>,
    /// Each card given a new key ([`Event::Rekeyed`]), from its old one:
    /// what holds a key follows it ([`Fold::key_now`]), until another card
    /// is told under the old key and has it for its own.
    pub(crate) rekeyed: Vec<(String, String)>,
    /// The keys of the cards put in with no serial since a page last looked:
    /// each is its reader's path, and the lines the page has under it are of
    /// the card that was there before.
    pub(crate) put_in: Vec<String>,
}

impl Fold {
    /// The key a card known by `key` has now, its renames followed.
    pub(crate) fn key_now(&self, key: &str) -> String {
        rekeyed(&self.rekeyed, key)
    }

    pub(crate) fn apply(&mut self, event: Event) {
        match event {
            Event::Watched { failed } => {
                self.watched = true;
                self.failed = failed;
            }
            Event::Card(card) => {
                self.idle = false;
                match self.cards.iter_mut().find(|c| c.key == card.key) {
                    Some(known) => *known = *card,
                    None => {
                        // Its key is its own, whichever card had it before,
                        // and with no serial so are the lines told under it.
                        self.rekeyed.retain(|(from, _)| *from != card.key);
                        if card.found.volume.serial.is_none() {
                            self.logs.retain(|(key, _)| *key != card.key);
                            self.put_in.retain(|key| *key != card.key);
                            self.put_in.push(card.key.clone());
                        }
                        self.cards.push(*card);
                        self.cards.sort_by_key(|c| c.drive().to_lowercase());
                    }
                }
            }
            Event::Progress { key, run } => {
                if let Some(card) = self.cards.iter_mut().find(|c| c.key == key) {
                    card.run = Some(run);
                }
            }
            Event::Gone { key } => self.cards.retain(|c| c.key != key),
            Event::Rekeyed { from, to } => {
                if let Some(card) = self.cards.iter_mut().find(|c| c.key == from) {
                    card.key = to.clone();
                }
                // What no page has taken yet is told of it still.
                let logs = self.logs.iter_mut().map(|(key, _)| key);
                let notes = self.notes.iter_mut().filter_map(|note| match note {
                    Note::Read { key } => Some(key),
                    _ => None,
                });
                for key in logs.chain(notes).filter(|key| **key == from) {
                    *key = to.clone();
                }
                self.rekeyed.push((from, to));
            }
            Event::Log { key, item } => {
                self.logs.push((key, item));
                // A page reads them as they come; with none up, the last few.
                if self.logs.len() > 400 {
                    self.logs.drain(..200);
                }
            }
            Event::Note(note) => {
                self.notes.push(note);
                if self.notes.len() > 8 {
                    self.notes.remove(0);
                }
            }
            Event::Idle => self.idle = true,
        }
    }

    /// The card whose sync runs, if one does.
    pub(crate) fn syncing(&self) -> Option<&CardView> {
        self.cards.iter().find(|c| c.syncing())
    }

    /// The card a sync is under way or paused on: what the tab's
    /// percentage and the mini player's line follow (clauses 16, 55).
    pub(crate) fn sync_mark(&self) -> Option<(&CardView, u8, bool)> {
        if let Some(card) = self.syncing() {
            return Some((card, card.percent().unwrap_or(0), false));
        }
        let paused = self.cards.iter().find(|c| c.paused().is_some())?;
        let pct = match &paused.ended {
            Some(Ended::Paused { bytes: (done, all), .. }) if *all > 0 => (done * 100 / all) as u8,
            _ => 0,
        };
        Some((paused, pct.min(100), true))
    }
}

// ── The worker ──────────────────────────────────────────────────────────────

/// A job's answer.
pub(crate) enum JobDone {
    /// The card read, and its server's answer to a dry run.
    Read(Result<Box<Facts>, String>),
    Looked(Next),
    Fit(u64, Next),
    /// Ok(false): written, but for what [`Note::NotSaved`] says.
    SetUp(Result<bool, String>),
    Applied(Result<bool, String>),
    Plays(Result<Tally, String>),
    Ejected(Result<(), String>),
    Synced(Box<Finished>),
    /// A look that couldn't open the card: tried again at the next look at
    /// the readers, a few times ([`REOPENS`]).
    Unopened,
}

/// What a sync's thread came back with.
pub(crate) struct Finished {
    synced: Option<sync::Synced>,
    /// Why it couldn't start (the server, the card), when it didn't.
    why: Option<String>,
    /// The tracks by library on the card, for the stronger gate's counts.
    by_library: Vec<(String, usize)>,
    /// The removals' libraries: each path's vpath, from the ledger.
    removal_libs: Vec<String>,
    /// The listener stopped it.
    stopped: bool,
}

/// Starts the worker on its own thread: the link to it and its reports.
pub(crate) fn spawn(setup: Setup) -> (Link, Receiver<Event>) {
    let (tx, rx) = channel();
    let (out, events) = channel();
    let link = Link { tx: tx.clone() };
    let worker = Worker::new(setup, tx, out);
    std::thread::Builder::new()
        .name("card-transfer".into())
        .spawn(move || worker.run(rx))
        .expect("the transfer worker's thread");
    (link, events)
}

/// The one sync: its card, by its slot's key, and its stop. The slot may be
/// given up since ([`Cmd::GiveUp`]): its card, put back, waits for the
/// run's end, which comes under this key.
struct Running {
    key: SlotKey,
    stop: Arc<AtomicBool>,
}

struct Slot {
    view: CardView,
    /// The view's key, shared with its jobs and its sync.
    key: SlotKey,
    /// Read again once the job on it is done.
    look_again: bool,
    /// Its look couldn't open the card: read again at the next look at the
    /// readers, while it is still listed. And the looks in a row that
    /// couldn't ([`REOPENS`]).
    reopen: bool,
    unopened: u32,
    /// The server link its last sync ran with (its id and sign-in): a sync
    /// paused for the sign-in goes on only under another.
    synced_with: Option<(String, Option<String>)>,
    /// Its last tell of progress.
    told: Option<Instant>,
    /// A paused sync's retry: when, and its gates.
    retry: Option<(u64, Allow)>,
    /// What was last asked of its server, for a retry's backoff.
    tries: u32,
    /// The run's files written beside one of the same name (` (2)`): where
    /// the server's copy of a file the listener changed went.
    copies: Vec<String>,
    /// Commands for it that came while a job ran on it: run after.
    deferred: Vec<Cmd>,
}

impl Slot {
    fn new(view: CardView) -> Slot {
        Slot {
            key: SlotKey::new(&view.key),
            view,
            look_again: false,
            reopen: false,
            unopened: 0,
            synced_with: None,
            told: None,
            retry: None,
            tries: 0,
            copies: Vec::new(),
            deferred: Vec::new(),
        }
    }
}

struct Worker {
    setup: Setup,
    me: Sender<In>,
    out: Sender<Event>,
    servers: Vec<ServerLink>,
    slots: Vec<Slot>,
    running: Option<Running>,
    /// Syncs waiting their turn, with their gates' answers.
    queue: Vec<(String, Allow)>,
    quitting: bool,
    /// Each slot given a new key, from its old one ([`Event::Rekeyed`]): a
    /// command sent under the old key reaches it, until another card is
    /// listed there and has that key for its own.
    rekeyed: Vec<(String, String)>,
}

impl Worker {
    fn new(setup: Setup, me: Sender<In>, out: Sender<Event>) -> Worker {
        Worker {
            setup,
            me,
            out,
            servers: Vec::new(),
            slots: Vec::new(),
            running: None,
            queue: Vec::new(),
            quitting: false,
            rekeyed: Vec::new(),
        }
    }

    fn run(mut self, inbox: Receiver<In>) {
        let mut next_watch = Instant::now();
        loop {
            if Instant::now() >= next_watch {
                self.watch();
                self.retries();
                next_watch = Instant::now() + self.setup.every;
            }
            let wait = next_watch.saturating_duration_since(Instant::now());
            match inbox.recv_timeout(wait) {
                Ok(message) => self.hear(message),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.quitting && self.running.is_none() {
                let _ = self.out.send(Event::Idle);
                return;
            }
        }
    }

    /// What came in: a command, or an answer, its card's by the key that
    /// card has now. What a job read is its own slot's alone: with its card
    /// taken out, the card at its key by then is the next one there, or
    /// itself put back, and is read for itself. What a job did, or a run,
    /// has that card read once more.
    fn hear(&mut self, message: In) {
        match message {
            In::Cmd(cmd) => self.cmd(cmd),
            In::Job(key, done) => {
                let read = matches!(
                    done,
                    JobDone::Read(_) | JobDone::Looked(_) | JobDone::Unopened | JobDone::Fit(..)
                );
                // No slot's key is empty.
                let its = !read || self.slots.iter().any(|s| s.key.same(&key));
                let key = if its { key.now() } else { String::new() };
                self.done(&key, done)
            }
            In::RunEvent(key, event) => self.progress(&key.now(), event),
        }
    }

    fn tell(&self, event: Event) {
        let _ = self.out.send(event);
    }

    fn slot(&mut self, key: &str) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|s| s.view.key == key)
    }

    fn told(&self, key: &str) {
        if let Some(slot) = self.slots.iter().find(|s| s.view.key == key) {
            self.tell(Event::Card(Box::new(slot.view.clone())));
        }
    }

    // ── The readers ─────────────────────────────────────────────────────────

    /// The readers looked at: cards put in are read, cards taken out go —
    /// but for a card in its sync, which keeps its tab (clause 53).
    fn watch(&mut self) {
        let found = match self.setup.volumes.find() {
            Ok(found) => found,
            Err(e) => {
                self.tell(Event::Watched { failed: Some(e.to_string()) });
                return;
            }
        };
        let hidden = self.setup.home.cards();
        let shown: Vec<Found> = found
            .into_iter()
            .filter(listed)
            .filter(|f| f.volume.serial.as_ref().is_none_or(|s| !hidden.is_hidden(&s.to_string())))
            .collect();
        for f in &shown {
            self.serial_came(f);
        }
        // Gone, or another card in that reader now (another serial).
        let gone: Vec<String> = self
            .slots
            .iter()
            .filter(|s| !s.view.out)
            .filter(|s| {
                !shown.iter().any(|f| key_of(f) == s.view.key && same_volume(f, &s.view.found))
            })
            .map(|s| s.view.key.clone())
            .collect();
        for key in gone {
            self.taken_out(&key);
        }
        // A card taken out mid-run, back in any reader: the run goes on
        // from its last save at the next Sync. Back in the reader its run
        // still names, before the run met the gap, the run goes on as it
        // was: its tab, its progress and its quit gate keep their slot.
        for f in &shown {
            let key = key_of(f);
            let back = self.slots.iter().position(|s| s.view.out && same_volume(f, &s.view.found));
            if let Some(at) = back {
                let running = self.running.as_ref().is_some_and(|r| r.key.is(&key));
                if running && self.slots[at].view.key == key {
                    self.slots[at].view.out = false;
                    self.told(&key);
                    continue;
                }
                let slot = self.slots.remove(at);
                self.tell(Event::Gone { key: slot.view.key.clone() });
            }
            if self.slots.iter().any(|s| s.view.key == key) {
                self.seen_again(&key, f);
                let reopen = self.slot(&key).is_some_and(|s| std::mem::take(&mut s.reopen));
                if reopen {
                    self.look(&key);
                }
                continue;
            }
            // The key is this card's from here on: a command under it goes
            // no more to the card that had it before and was re-keyed.
            self.rekeyed.retain(|(from, _)| *from != key);
            self.slots.push(Slot::new(CardView::new(f.clone())));
            self.told(&key);
            if f.accepted() {
                self.tell(Event::Note(Note::PutIn { drive: drive_of(f) }));
                self.look(&key);
            }
        }
        self.tell(Event::Watched { failed: None });
    }

    /// A card listed with no serial at first (Linux's lsblk may list a UUID
    /// late), its key its path alone, that `found` lists now with one: the
    /// slot takes the key with the serial, and stays the same card, its run,
    /// its queue place and the commands put off on it with it. Never one
    /// taken out, nor two of a kind.
    /// Only while it is the card the slot read: its root's card id, when the
    /// slot read one, else the listing's label and size ([`listed_alike`]).
    /// Another card in that reader by then is another card: the slot is
    /// taken out (the look at the readers finds it gone) and the card put
    /// in gets a slot of its own.
    fn serial_came(&mut self, found: &Found) {
        if found.volume.serial.is_none() {
            return;
        }
        let (path, key) = (found.volume.path.display().to_string(), key_of(found));
        if self.slots.iter().any(|s| s.view.key == key) {
            return;
        }
        let same = |s: &Slot| {
            let was = &s.view.found.volume;
            s.view.key == path && !s.view.out && was.serial.is_none() && was.fs == found.volume.fs
        };
        let Some(at) = self.slots.iter().position(same) else { return };
        let slot = &self.slots[at];
        if !listed_alike(&slot.view.found.volume, &found.volume) {
            return;
        }
        if let Some(card_id) = slot.view.facts().and_then(|f| f.root).map(|r| r.0) {
            let card = self.setup.volumes.open(found);
            if card.and_then(|c| volume::root_card_id(&*c)) != Some(card_id) {
                return;
            }
        }
        let slot = &mut self.slots[at];
        slot.view.key = key.clone();
        slot.view.found.volume.serial = found.volume.serial.clone();
        slot.key.set(&key);
        for old in slot.deferred.iter_mut().filter_map(Cmd::key_mut) {
            *old = key.clone();
        }
        // The run it waits for, begun on a slot given up since.
        if let Some(running) = self.running.as_ref().filter(|r| r.key.is(&path)) {
            running.key.set(&key);
        }
        for (k, _) in self.queue.iter_mut().filter(|(k, _)| *k == path) {
            *k = key.clone();
        }
        self.rekeyed.push((path.clone(), key.clone()));
        self.tell(Event::Rekeyed { from: path, to: key.clone() });
        self.told(&key);
    }

    /// A card that stays in, as the OS lists it now: its free space and its
    /// refusals are kept up to date (a remount that lifts a refusal reads
    /// it, one that brings one stops asking), never while a run is bound to
    /// it, whose plan was made for the card as it was.
    fn seen_again(&mut self, key: &str, found: &Found) {
        let running = self.running.as_ref().is_some_and(|r| r.key.is(key));
        let Some(slot) = self.slot(key) else { return };
        if running || slot.view.out || slot.view.found == *found {
            return;
        }
        let was = slot.view.found.accepted();
        slot.view.found = found.clone();
        let now = found.accepted();
        if was != now {
            slot.view.read = if now { Read::Reading } else { Read::Refused };
            slot.view.next = Next::Unasked;
        }
        self.told(key);
        if now && !was {
            self.look(key);
        }
    }

    fn taken_out(&mut self, key: &str) {
        let running = self.running.as_ref().is_some_and(|r| r.key.is(key));
        let Some(at) = self.slots.iter().position(|s| s.view.key == key) else { return };
        let drive = self.slots[at].view.drive();
        let card = self.slots[at].view.name().unwrap_or_else(|| drive.clone());
        if running {
            // Its run stops on its own at its next write (the card is gone);
            // the tab stays, marked out, until it is back or given up. While it
            // asks for its waveforms that write may be half an hour off: it
            // stops asking now, or at the first ask if that is still to come
            // ([`Worker::progress`]). Any earlier, it goes on: back in the reader
            // before its next write, it never met the gap.
            let slot = &mut self.slots[at];
            slot.view.out = true;
            if slot.view.run.as_ref().is_some_and(|r| r.phase == Phase::Waves)
                && let Some(running) = &self.running
            {
                running.stop.store(true, Ordering::SeqCst);
            }
            let (at_n, of) = slot.view.run.as_ref().map_or((0, 0), |r| (r.done_files, r.files));
            self.tell(Event::Note(Note::OutRun { drive, card, at: at_n, of }));
            self.told(key);
            return;
        }
        let slot = self.slots.remove(at);
        self.queue.retain(|(k, _)| k != key);
        if slot.view.found.accepted() {
            self.tell(Event::Note(Note::Out { drive, card }));
        }
        self.tell(Event::Gone { key: key.to_string() });
    }

    /// Paused syncs whose time has come go on.
    fn retries(&mut self) {
        let now = self.setup.home.now();
        let due: Vec<(String, Allow)> = self
            .slots
            .iter_mut()
            .filter_map(|s| match s.retry.take() {
                Some((at, allow)) if at <= now => Some((s.view.key.clone(), allow)),
                other => {
                    s.retry = other;
                    None
                }
            })
            .collect();
        for (key, allow) in due {
            self.sync(&key, allow);
        }
    }

    // ── Commands ────────────────────────────────────────────────────────────

    fn cmd(&mut self, mut cmd: Cmd) {
        // Sent under a key its card has had to give up since (its serial
        // came): the command follows the card, or a press in that moment
        // would be lost without a word.
        if let Some(key) = cmd.key_mut() {
            *key = rekeyed(&self.rekeyed, key);
        }
        // A job on a card waits for the one under way on it, a sync's too.
        let job_key = match &cmd {
            Cmd::SetUp { key, .. }
            | Cmd::Apply { key, .. }
            | Cmd::Plays { key }
            | Cmd::Eject { key }
            | Cmd::NewIdentity { key } => Some(key.clone()),
            _ => None,
        };
        if let Some(key) = job_key {
            let running = self.running.as_ref().is_some_and(|r| r.key.is(&key));
            if let Some(slot) = self.slot(&key)
                && (slot.view.busy.is_some() || running)
            {
                slot.deferred.push(cmd);
                return;
            }
        }
        match cmd {
            Cmd::Servers(servers) => {
                let changed = servers != self.servers;
                self.servers = servers;
                if changed {
                    // Each card's server again; a card that couldn't be asked
                    // is asked now (one being read is read again after).
                    let keys: Vec<String> = self.slots.iter().map(|s| s.view.key.clone()).collect();
                    for key in keys {
                        let link = |s: &Slot| s.view.server.link().map(|l| (l.id.clone(), l.token.clone()));
                        let was = self.slot(&key).and_then(|s| link(s));
                        self.resolve(&key);
                        // A sync paused for a sign-in goes on once its server's
                        // sign-in is another (clause 52: the card says it will).
                        let signed_in = self.slot(&key).is_some_and(|s| {
                            let now = link(s);
                            let paused = matches!(s.view.paused(), Some(Pause::SignIn));
                            paused && !s.view.out && now.as_ref().is_some_and(|l| l.1.is_some()) && now != was
                        });
                        if signed_in {
                            let allow = self.slot(&key).map(|s| finished_allow(&s.view)).unwrap_or_default();
                            self.sync(&key, allow);
                            continue;
                        }
                        let ask = self.slot(&key).is_some_and(|s| {
                            let unasked = matches!(
                                s.view.next,
                                Next::Unasked | Next::SignIn { .. } | Next::Unreached { .. }
                            );
                            s.view.found.accepted() && !s.view.out && unasked
                        });
                        if ask {
                            self.look(&key);
                        }
                    }
                }
            }
            Cmd::Look { key } => self.look(&key),
            Cmd::Fit { key, want, seq } => self.fit(&key, *want, seq),
            Cmd::SetUp { key, want } => self.set_up(&key, *want),
            Cmd::Apply { key, want } => self.apply(&key, *want),
            Cmd::Sync { key, allow } => {
                if let Some(slot) = self.slot(&key) {
                    slot.retry = None;
                    slot.view.gate = None;
                }
                self.sync(&key, *allow)
            }
            Cmd::DontWait { key } => {
                self.queue.retain(|(k, _)| *k != key);
                // A sync that started meanwhile is no longer waiting.
                let running = self.running.as_ref().is_some_and(|r| r.key.is(&key));
                if let Some(slot) = self.slot(&key).filter(|_| !running) {
                    slot.view.run = None;
                }
                self.told(&key);
            }
            Cmd::Stop { key } => {
                if let Some(running) = self.running.as_ref().filter(|r| r.key.is(&key)) {
                    running.stop.store(true, Ordering::SeqCst);
                    if let Some(slot) = self.slot(&key)
                        && let Some(run) = slot.view.run.as_mut()
                    {
                        run.stopping = true;
                    }
                    self.told(&key);
                }
            }
            Cmd::StopPause { key } => {
                if let Some(slot) = self.slot(&key) {
                    slot.retry = None;
                    if let Some(Ended::Paused { at, of, .. }) = slot.view.ended.clone() {
                        slot.view.ended = Some(Ended::Stopped { at, of });
                    }
                }
                self.told(&key);
            }
            Cmd::Plays { key } => self.plays(&key),
            Cmd::Eject { key } => self.eject(&key),
            Cmd::Hide { key } => {
                let serial = self.slot(&key).and_then(|s| s.view.found.volume.serial.clone());
                if let Some(serial) = serial {
                    let serial = serial.to_string();
                    let _ = self.setup.home.update_cards(&mut |cards| cards.hide(&serial));
                    self.slots.retain(|s| s.view.key != key);
                    self.tell(Event::Gone { key });
                }
            }
            Cmd::ShowHidden => {
                if !self.setup.home.cards().hidden.is_empty() {
                    let _ = self.setup.home.update_cards(&mut Cards::show_hidden);
                    self.watch();
                }
            }
            Cmd::NewIdentity { key } => {
                let facts = self.slot(&key).and_then(|s| s.view.facts().cloned());
                if let Some(name) = facts.map(|f| f.name().unwrap_or("").to_string()) {
                    let picked = self.picked(&key);
                    self.job(&key, Job::SetUp, move |card, _, home, _| {
                        let ask = setup::Ask { label: name, new_identity: true };
                        let before = home.cards();
                        let mut cards = before.clone();
                        let mut envs = home.envs();
                        let done = setup::set_up_as(card, &ask, &picked, &mut *envs, &mut cards, &mut |_| {});
                        let done = done.map(|_| true).map_err(|stop| stop.to_string());
                        if done.is_ok() {
                            let _ = keep_cards(home, &before, &cards);
                        }
                        JobDone::SetUp(done)
                    });
                }
            }
            Cmd::GiveUp { key } => {
                if self.slot(&key).is_some_and(|s| s.view.out) {
                    self.slots.retain(|s| s.view.key != key);
                    self.tell(Event::Gone { key });
                }
            }
            Cmd::Dismiss { key } => {
                if let Some(slot) = self.slot(&key) {
                    slot.view.gate = None;
                }
                self.told(&key);
            }
            Cmd::LeaveOut { key, peer } => {
                let id = self.slot(&key).and_then(|s| s.view.facts()).and_then(|f| f.root);
                if let Some((id, ..)) = id {
                    let left = self.setup.home.update_cards(&mut |cards| cards.leave_out(id, peer));
                    if let Err(why) = left {
                        self.tell(Event::Note(Note::Failed { why }));
                    }
                }
                if let Some(slot) = self.slot(&key) {
                    let mut asks = slot.view.gate.take().unwrap_or_default();
                    asks.retain(|g| *g != Gate::Proxy { peer });
                    slot.view.gate = (!asks.is_empty()).then_some(asks);
                }
                self.told(&key);
            }
            Cmd::Quit => {
                // The syncs waiting their turn never start (the quit's wait
                // is for the running one's save alone).
                self.quitting = true;
                let waiting: Vec<String> = self.queue.drain(..).map(|(key, _)| key).collect();
                for key in waiting {
                    if let Some(slot) = self.slot(&key) {
                        slot.view.run = None;
                    }
                    self.told(&key);
                }
                if let Some(running) = &self.running {
                    running.stop.store(true, Ordering::SeqCst);
                }
            }
        }
    }

    /// The card's server, by the key it names (clause 3a).
    fn resolve(&mut self, key: &str) {
        let servers = self.servers.clone();
        let Some(slot) = self.slot(key) else { return };
        let Some(facts) = slot.view.facts().cloned() else { return };
        slot.view.server = server_of(&facts, &servers, slot.view.take_over);
    }

    /// A job on `key`'s card, on a thread of its own: `work` gets the card,
    /// the home and its server's link; one job a card at a time.
    fn job<F>(&mut self, key: &str, job: Job, work: F)
    where
        F: FnOnce(&dyn CardWrite, &Found, &dyn Home, Option<ServerLink>) -> JobDone + Send + 'static,
    {
        let running = self.running.as_ref().is_some_and(|r| r.key.is(key));
        let Some(slot) = self.slot(key) else { return };
        // A card taken out is asked nothing until it is back (clause 53).
        if slot.view.out {
            return;
        }
        if slot.view.busy.is_some() || running || !slot.view.found.accepted() {
            if job == Job::Look {
                slot.look_again = true;
            }
            return;
        }
        slot.view.busy = Some(job);
        let (found, its) = (slot.view.found.clone(), slot.key.clone());
        let link = slot.view.server.link().cloned();
        let (volumes, home) = (self.setup.volumes.clone(), self.setup.home.clone());
        let me = self.me.clone();
        self.told(key);
        spawn_caught(JOB_THREAD, move || {
            // The card as it is now: its free space at the job's start.
            let done = unbroken(job, || {
                match volumes.open_now(&found) {
                    Some((card, now)) => work(&*card, &now, &*home, link),
                    None => unopened(job),
                }
            });
            let _ = me.send(In::Job(its, done));
        });
    }

    /// The card at `key` as the listener picked it: its volume serial, and
    /// its root's card id once read. A job's or a sync's card that is
    /// another now is written nothing.
    fn picked(&self, key: &str) -> Expect {
        let Some(slot) = self.slots.iter().find(|s| s.view.key == key) else { return Expect::default() };
        let card_id = slot.view.facts().and_then(|f| f.root).map(|r| r.0);
        Expect { serial: slot.view.found.volume.serial.clone(), card_id, commit_id: None }
    }

    /// Reads the card, then asks its server what a sync would do.
    fn look(&mut self, key: &str) {
        let servers = self.servers.clone();
        let Some(slot) = self.slot(key) else { return };
        let (take_over, serial) = (slot.view.take_over, slot.view.found.volume.serial.clone());
        let its = slot.key.clone();
        let me = self.me.clone();
        self.job(key, Job::Look, move |card, now, home, _| {
            let facts = match read(card, &home.cards()) {
                Ok(facts) => facts,
                Err(e) => return JobDone::Read(Err(e)),
            };
            let _ = me.send(In::Job(its, JobDone::Read(Ok(Box::new(facts.clone())))));
            let server = server_of(&facts, &servers, take_over);
            // A card its settings gave another server is asked as its
            // take-over would run.
            let answers = Answers { new_servers: take_over, ..Answers::default() };
            let link = server.link();
            let (also, same_server) = (also_of(link), same_server(&facts, link, take_over));
            let picked = Expect { serial, ..Expect::default() };
            let ask = sync::Ask { answers, also, same_server, picked, ..sync::Ask::default() };
            match (facts.set_up(), link) {
                (true, Some(link)) if link.base.is_ok() => {
                    JobDone::Looked(dry_run(card, home, link, &ask, now.volume.space))
                }
                _ => JobDone::Looked(Next::Unasked),
            }
        });
    }

    /// A dry run with the sheet's settings: the fit line. Another server
    /// than the card's is planned as its take-over would run (the gate's
    /// yes): its files a server of their own.
    fn fit(&mut self, key: &str, want: Want, seq: u64) {
        let servers = self.servers.clone();
        let Some(slot) = self.slot(key) else { return };
        if slot.view.out {
            // Taken out: nothing to work out a fit on (clause 53).
            slot.view.fit = Some((seq, Next::Unasked));
            self.told(key);
            return;
        }
        let Some(facts) = slot.view.facts().cloned() else { return };
        let current = slot.view.server.link().map(|l| l.id.clone());
        let take_over = want.server.is_some() && want.server != current;
        let link = match &want.server {
            Some(id) => servers.iter().find(|s| s.id == *id).cloned(),
            None => slot.view.server.link().cloned(),
        };
        slot.view.fit = Some((seq, Next::Asking));
        let Some(link) = link.filter(|l| l.base.is_ok() && facts.set_up()) else {
            slot.view.fit = Some((seq, Next::Unasked));
            self.told(key);
            return;
        };
        let (found, its) = (slot.view.found.clone(), slot.key.clone());
        let picked = self.picked(key);
        let (volumes, home) = (self.setup.volumes.clone(), self.setup.home.clone());
        let me = self.me.clone();
        self.told(key);
        // A fit is a read alone (a dry run): it runs beside another job. Its
        // free space is the card's now.
        spawn_caught(FIT_THREAD, move || {
            // A fit that breaks says so, never "asking" for ever.
            let fit = || {
                match volumes.open_now(&found) {
                    Some((card, now)) => {
                        let ask = sync::Ask {
                            libraries: want.libraries.clone(),
                            change: want.change(None),
                            answers: Answers { new_servers: take_over, ..Answers::default() },
                            also: also_of(Some(&link)),
                            same_server: same_server(&facts, Some(&link), take_over),
                            picked,
                            ..sync::Ask::default()
                        };
                        dry_run(&*card, &*home, &link, &ask, now.volume.space)
                    }
                    None => Next::Refused("the volume can't be opened".into()),
                }
            };
            let next = std::panic::catch_unwind(std::panic::AssertUnwindSafe(fit));
            let next = next.unwrap_or_else(|_| Next::Refused(BROKE.into()));
            let _ = me.send(In::Job(its, JobDone::Fit(seq, next)));
        });
    }

    fn set_up(&mut self, key: &str, want: Want) {
        let servers = self.servers.clone();
        let picked = self.picked(key);
        self.job(key, Job::SetUp, move |card, _, home, _| {
            let ask = setup::Ask { label: want.name.trim().to_string(), new_identity: false };
            let before = home.cards();
            let mut cards = before.clone();
            let mut envs = home.envs();
            let set = setup::set_up_as(card, &ask, &picked, &mut *envs, &mut cards, &mut |_| {});
            let done = match set {
                Ok(done) => done,
                Err(stop) => return JobDone::SetUp(Err(stop.to_string())),
            };
            let _ = keep_cards(home, &before, &cards);
            let link = want.server.as_ref().and_then(|id| servers.iter().find(|s| s.id == *id));
            // The card it set up, by the id it has now.
            let picked = Expect { card_id: Some(done.card_id), ..picked };
            JobDone::SetUp(store(card, home, &picked, &want, link))
        });
    }

    fn apply(&mut self, key: &str, want: Want) {
        let servers = self.servers.clone();
        let current = self.slot(key).and_then(|s| s.view.server.link().map(|l| l.id.clone()));
        if let Some(slot) = self.slot(key) {
            if slot.view.out {
                return;
            }
            // Another server chosen: the next sync takes the card over.
            slot.view.take_over = want.server.is_some() && want.server != current;
        }
        let picked = self.picked(key);
        self.job(key, Job::Apply, move |card, _, home, _| {
            let link = want.server.as_ref().and_then(|id| servers.iter().find(|s| s.id == *id));
            JobDone::Applied(store(card, home, &picked, &want, link))
        });
    }

    fn plays(&mut self, key: &str) {
        let picked = self.picked(key);
        self.job(key, Job::Plays, move |card, _, home, link| {
            // The card the listener picked, as the other jobs check it: it
            // writes nothing, but would send another card's plays.
            if let Err(why) = is_picked(card, &picked) {
                return JobDone::Plays(Err(why));
            }
            let Some(link) = link else { return JobDone::Plays(Err("no server".into())) };
            let client = match link.client() {
                Ok(client) => client,
                Err(why) => return JobDone::Plays(Err(why)),
            };
            let (tally, _) = history::plays_of(card, &client, false, home.plays(), home.now());
            if tally.failed {
                return JobDone::Plays(Err(tally.notes.join("; ")));
            }
            JobDone::Plays(Ok(tally))
        });
    }

    fn eject(&mut self, key: &str) {
        let running = self.running.as_ref().is_some_and(|r| r.key.is(key));
        let Some(slot) = self.slot(key) else { return };
        if running || slot.view.busy.is_some() || slot.view.out {
            return;
        }
        slot.view.busy = Some(Job::Eject);
        let (found, its) = (slot.view.found.clone(), slot.key.clone());
        let (volumes, me) = (self.setup.volumes.clone(), self.me.clone());
        self.told(key);
        spawn_caught(EJECT_THREAD, move || {
            let done = unbroken(Job::Eject, || JobDone::Ejected(volumes.eject(&found)));
            let _ = me.send(In::Job(its, done));
        });
    }

    /// The answers a sync of `key`'s card runs with: `allow`, the take-over
    /// its settings chose (the another-server gate's yes wrote them), and
    /// the peers the proxy gate's no left out of its syncs here.
    fn answers_for(&mut self, key: &str, mut allow: Allow) -> Allow {
        let Some(slot) = self.slot(key) else { return allow };
        allow.take_over |= slot.view.take_over;
        let id = slot.view.facts().and_then(|f| f.root).map(|r| r.0);
        let left_out = id.map(|id| self.setup.home.cards().left_out(id)).unwrap_or_default();
        for peer in left_out {
            if !allow.leave_out.contains(&peer) && !allow.proxy_copies.contains(&peer) {
                allow.leave_out.push(peer);
            }
        }
        allow
    }

    /// A sync: started, or queued behind the running one (clause 56), with
    /// [`Worker::answers_for`] its card.
    fn sync(&mut self, key: &str, allow: Allow) {
        if self.quitting {
            return;
        }
        let allow = self.answers_for(key, allow);
        let running_here = self.running.as_ref().is_some_and(|r| r.key.is(key));
        let another = self.running.is_some();
        let started = self.setup.home.now();
        let accepted: Vec<PathBuf> = self
            .slots
            .iter()
            .filter(|s| s.view.found.accepted())
            .map(|s| s.view.found.volume.path.clone())
            .collect();
        let Some(slot) = self.slots.iter_mut().find(|s| s.view.key == key) else { return };
        if running_here || !slot.view.found.accepted() || slot.view.out {
            return;
        }
        if another || slot.view.busy.is_some() {
            slot.view.run = Some(Run { phase: Phase::Waiting, ..Run::default() });
            self.queue.retain(|(k, _)| k != key);
            self.queue.push((key.to_string(), allow));
            self.told(key);
            return;
        }
        let Some(link) = slot.view.server.link().cloned() else {
            slot.view.ended = Some(Ended::Failed("no server saved for this card".into()));
            self.told(key);
            return;
        };
        slot.synced_with = Some((link.id.clone(), link.token.clone()));
        let facts = slot.view.facts().cloned().unwrap_or_default();
        let picked = Expect {
            serial: slot.view.found.volume.serial.clone(),
            card_id: facts.root.map(|r| r.0),
            commit_id: None,
        };
        slot.view.ended = None;
        slot.view.gate = None;
        slot.view.run = Some(Run { phase: Phase::Listing, started, ..Run::default() });
        let (found, its) = (slot.view.found.clone(), slot.key.clone());
        let stop = Arc::new(AtomicBool::new(false));
        self.running = Some(Running { key: its.clone(), stop: stop.clone() });
        let (volumes, home) = (self.setup.volumes.clone(), self.setup.home.clone());
        let me = self.me.clone();
        self.told(key);
        spawn_caught(SYNC_THREAD, move || {
            let (volumes, home) = (&*volumes, &*home);
            let on = Card { found: &found, volumes, home, link: &link, facts: &facts, picked: &picked };
            // A sync that breaks ends with why, never "running" for ever.
            let run = std::panic::AssertUnwindSafe(|| run_sync(&on, &allow, stop.clone(), accepted, &me, &its));
            let finished = std::panic::catch_unwind(run).unwrap_or_else(|_| Finished {
                synced: None,
                why: Some(BROKE.into()),
                by_library: Vec::new(),
                removal_libs: Vec::new(),
                stopped: false,
            });
            let _ = me.send(In::Job(its, JobDone::Synced(Box::new(finished))));
        });
    }

    /// The next sync waiting its turn, if any, once the running one ends.
    fn next_in_queue(&mut self) {
        if self.running.is_some() || self.queue.is_empty() || self.quitting {
            return;
        }
        let (key, allow) = self.queue.remove(0);
        self.sync(&key, allow);
    }

    // ── Reports ─────────────────────────────────────────────────────────────

    fn progress(&mut self, key: &str, event: RunEvent) {
        let now = self.setup.home.now();
        let Some(slot) = self.slot(key) else { return };
        let Some(run) = slot.view.run.as_mut() else { return };
        let mut log = None;
        let phase_was = run.phase;
        match &event {
            RunEvent::Listed => run.phase = Phase::Planning,
            RunEvent::Planned { files, bytes } => {
                run.phase = if *files == 0 { Phase::Index } else { Phase::Copying };
                (run.files, run.bytes) = (*files, *bytes);
            }
            RunEvent::Progress { path, bytes } => {
                run.now = Some(path.clone());
                let elapsed = now.saturating_sub(run.started).max(1) as f64;
                let so_far = run.done_bytes + bytes;
                run.rate = Some(so_far as f64 / elapsed);
            }
            RunEvent::Wrote { path, bytes } => {
                run.done_files += 1;
                run.done_bytes += bytes;
                if run.done_files >= run.files {
                    run.phase = Phase::Index;
                    run.now = None;
                }
                if path.contains(" (") && slot.copies.len() < 1000 {
                    slot.copies.push(path.clone());
                }
            }
            RunEvent::Failed { server_path, why } => {
                run.skipped += 1;
                run.done_files += 1;
                // A run whose last file failed is past its copying all the
                // same, as one whose last file was written.
                if run.done_files >= run.files {
                    run.phase = Phase::Index;
                    run.now = None;
                }
                log = Some(LogItem::Skipped { path: server_path.clone(), why: why.clone() });
            }
            RunEvent::Committed { last, .. } => {
                run.saved = Some(now);
                if *last {
                    run.phase = Phase::Verifying;
                }
            }
            RunEvent::Unchanged => run.phase = Phase::Verifying,
            RunEvent::Waves { done, of } => {
                run.phase = Phase::Waves;
                run.now = None;
                run.waves = (*done, *of);
            }
            _ => {}
        }
        // Taken out before its first ask (while the Auto DJ index was read, say):
        // nothing would stop the asking till its next write, half an hour off.
        let asks_out = slot.view.out && matches!(event, RunEvent::Waves { .. });
        let counts = matches!(event, RunEvent::Progress { .. } | RunEvent::Waves { .. });
        // The last waveform is told at once: a count the throttle held back
        // at the end would be the one the command line never says.
        let last = matches!(event, RunEvent::Waves { done, of } if done >= of);
        let urgent = run.phase != phase_was || !counts || last;
        let due = slot.told.is_none_or(|t| t.elapsed() >= TELL_EVERY);
        if urgent || due {
            slot.told = Some(Instant::now());
            let run = run.clone();
            self.tell(Event::Progress { key: key.to_string(), run });
        }
        if let Some(item) = log {
            self.tell(Event::Log { key: key.to_string(), item });
        }
        if asks_out && let Some(running) = self.running.as_ref().filter(|r| r.key.is(key)) {
            running.stop.store(true, Ordering::SeqCst);
        }
    }

    fn done(&mut self, key: &str, done: JobDone) {
        let now = self.setup.home.now();
        let mut resume = None;
        match done {
            JobDone::Read(read) => {
                let Some(slot) = self.slot(key) else { return };
                slot.unopened = 0;
                match read {
                    Ok(facts) => {
                        let first = slot.view.read == Read::Reading;
                        let (name, tracks) = (facts.name().unwrap_or("").to_string(), facts.tracks);
                        let revision = facts.root.map_or(0, |r| r.1);
                        slot.view.read = Read::Read(facts);
                        if first {
                            let item = LogItem::PutIn { card: name, revision, tracks };
                            self.tell(Event::Log { key: key.to_string(), item });
                        }
                        self.resolve(key);
                        let asking = self.slot(key).is_some_and(|s| {
                            let set_up = s.view.facts().is_some_and(Facts::set_up);
                            set_up && s.view.server.link().is_some()
                        });
                        if let Some(slot) = self.slot(key) {
                            slot.view.next = if asking { Next::Asking } else { Next::Unasked };
                        }
                    }
                    Err(why) => {
                        // The job is over: what waited for it goes now.
                        slot.view.read = Read::Failed(why);
                        slot.view.busy = None;
                    }
                }
                if self.slot(key).is_some_and(|s| s.view.busy.is_some()) {
                    // Read: its server is asked next, the job goes on.
                    self.told(key);
                    return;
                }
            }
            JobDone::Unopened => {
                let Some(slot) = self.slot(key) else { return };
                // Looked at again a few times; then a read that failed, so
                // the card says why and the command line's wait ends.
                if slot.unopened >= REOPENS {
                    return self.done(key, JobDone::Read(Err(UNOPENED.into())));
                }
                slot.unopened += 1;
                slot.view.busy = None;
                slot.reopen = true;
            }
            JobDone::Looked(next) => {
                if let Some(slot) = self.slot(key) {
                    slot.view.busy = None;
                    if let Next::Plan(plan) = &next {
                        let server = slot.view.server.link().map(|l| l.name.clone());
                        let (server, removed) = (server.unwrap_or_default(), plan.removals.len());
                        let (new, unchanged) = (plan.new, plan.unchanged);
                        let item = LogItem::Asked { server, new, removed, unchanged };
                        let plays = plan.tally.as_ref().map(|t| (t.new, plan.plays));
                        let key = key.to_string();
                        let _ = self.out.send(Event::Log { key: key.clone(), item });
                        // What the listing left out, which no server serves.
                        if plan.hidden.n > 0 {
                            let item = LogItem::Hidden(plan.hidden.clone());
                            let _ = self.out.send(Event::Log { key: key.clone(), item });
                        }
                        if let Some((new, send)) = plays.filter(|(new, _)| *new > 0) {
                            let item = LogItem::Plays { new, send };
                            let _ = self.out.send(Event::Log { key, item });
                        }
                    }
                }
                if let Some(slot) = self.slot(key) {
                    let first = slot.view.next == Next::Asking;
                    // Its server answers a look again under another sign-in
                    // than the paused sync ran with: it goes on (clause 52).
                    // Under the same one it waits: a server whose listing
                    // answers may still refuse its files, and going on then
                    // would only pause again, and again.
                    let paused = matches!(slot.view.paused(), Some(Pause::SignIn));
                    let link = slot.view.server.link().map(|l| (l.id.clone(), l.token.clone()));
                    let signed = link.as_ref().is_some_and(|l| l.1.is_some());
                    let another = signed && link != slot.synced_with;
                    if paused && another && matches!(next, Next::Plan(_)) && !slot.view.out {
                        resume = Some(finished_allow(&slot.view));
                    }
                    slot.view.next = next;
                    if first {
                        let _ = self.out.send(Event::Note(Note::Read { key: key.to_string() }));
                    }
                }
            }
            JobDone::Fit(seq, next) => {
                if let Some(slot) = self.slot(key)
                    && slot.view.fit.as_ref().is_some_and(|(s, _)| *s == seq)
                {
                    slot.view.fit = Some((seq, next));
                }
            }
            JobDone::SetUp(result) | JobDone::Applied(result) => {
                let card = self.slot(key).map(|s| s.view.name().unwrap_or_else(|| s.view.drive()));
                if let Some(slot) = self.slot(key) {
                    slot.view.busy = None;
                    slot.look_again = true;
                    match result {
                        Ok(true) => {}
                        Ok(false) => self.tell(Event::Note(Note::NotSaved { card: card.unwrap_or_default() })),
                        Err(why) => self.tell(Event::Note(Note::Failed { why })),
                    }
                }
            }
            JobDone::Plays(result) => {
                let link = self.slot(key).and_then(|s| s.view.server.link().cloned());
                let server = link.map(|l| l.name).unwrap_or_default();
                let state = self.slot(key).and_then(|s| s.view.facts()?.state.clone());
                let gift = state.is_some_and(|s| s.settings.for_someone_else);
                if let Some(slot) = self.slot(key) {
                    slot.view.busy = None;
                    slot.look_again = true;
                }
                match result {
                    Ok(tally) => {
                        // What the look and the post said, in the card's
                        // log: why some went nowhere, and the rest.
                        for line in tally.said() {
                            let item = LogItem::Said(line);
                            self.tell(Event::Log { key: key.to_string(), item });
                        }
                        // A card the listener's own again whose log holds
                        // plays of its time as someone else's: what went is
                        // said, and the log says why the rest didn't.
                        let n = tally.accepted + tally.duplicates;
                        if gift || (tally.gift > 0 && n == 0) {
                            self.tell(Event::Note(Note::PlaysGift));
                        } else {
                            self.tell(Event::Note(Note::PlaysSent { n, server }));
                        }
                    }
                    Err(why) => self.tell(Event::Note(Note::Failed { why })),
                }
            }
            JobDone::Ejected(result) => {
                let card = self.slot(key).map(|s| s.view.name().unwrap_or_else(|| s.view.drive()));
                if let Some(slot) = self.slot(key) {
                    slot.view.busy = None;
                }
                let card = card.unwrap_or_default();
                match result {
                    Ok(()) => self.tell(Event::Note(Note::Ejected { card })),
                    Err(why) => self.tell(Event::Note(Note::EjectFailed { card, why })),
                }
            }
            JobDone::Synced(finished) => {
                self.running = None;
                self.synced(key, *finished, now);
                // Its end is told before the sync waiting its turn starts:
                // no report ever shows two runs under way.
                self.told(key);
            }
        }
        // A command that waited for this job goes now, then a sync that
        // waited for it or for another's sync.
        let deferred = match self.slot(key) {
            Some(slot) if slot.view.busy.is_none() => std::mem::take(&mut slot.deferred),
            _ => Vec::new(),
        };
        let mut deferred = deferred.into_iter();
        if let Some(cmd) = deferred.next() {
            if let Some(slot) = self.slot(key) {
                slot.deferred.extend(deferred);
            }
            self.cmd(cmd);
        }
        if let Some(allow) = resume {
            self.sync(key, allow);
        }
        let again = self.slot(key).is_some_and(|s| s.look_again && s.view.busy.is_none());
        self.next_in_queue();
        if again && self.running.as_ref().is_none_or(|r| !r.key.is(key)) {
            if let Some(slot) = self.slot(key) {
                slot.look_again = false;
            }
            self.look(key);
        } else {
            self.told(key);
        }
    }

    /// A sync's end, as the card shows it (clauses 52–54).
    fn synced(&mut self, key: &str, finished: Finished, now: u64) {
        let Some(slot) = self.slot(key) else { return };
        let run = slot.view.run.take().unwrap_or_default();
        let (at, of) = (run.done_files, run.files);
        let took = now.saturating_sub(run.started);
        let name = slot.view.name().unwrap_or_else(|| slot.view.drive());
        let mut note = None;
        let mut retry = None;
        let Some(synced) = finished.synced else {
            let why = finished.why.unwrap_or_default();
            slot.view.ended = Some(Ended::Failed(why));
            self.told(key);
            return;
        };
        let peers_refused: Vec<(u32, String)> = synced
            .peers
            .iter()
            .filter(|p| p.status == PeerStatus::Refused)
            .map(|p| (p.id, p.why.clone().unwrap_or_default()))
            .collect();
        slot.view.ended = match &synced.end {
            sync::End::Dry => None,
            sync::End::Ran(outcome) => match &outcome.parked {
                None => {
                    let mut skipped: Vec<(String, String)> = outcome.report.failed.clone();
                    let refused = outcome.report.refused.iter();
                    let why = |s: &crate::device::card::names::Skipped| format!("{:?}", s.why);
                    skipped.extend(refused.map(|s| (s.server_path.clone(), why(s))));
                    let plays = synced.plays.as_ref().map_or(0, |t| t.accepted + t.duplicates);
                    match &outcome.verified {
                        Ok(()) => {
                            let tracks = outcome.records;
                            note = Some(Note::Synced { card: name.clone(), took, tracks });
                            match peers_refused.first() {
                                Some((peer, why)) => {
                                    Some(Ended::Refused { peer: *peer, why: why.clone() })
                                }
                                None => Some(Ended::Done { tracks, took, skipped, plays }),
                            }
                        }
                        Err(why) => Some(Ended::Failed(why.clone())),
                    }
                }
                Some(_) if finished.stopped => Some(Ended::Stopped { at, of }),
                Some(why) => {
                    let pause = match synced.resume_at {
                        Some(until) => {
                            let waiting = synced.peers.iter().find(|p| p.resume_at.is_some());
                            let peer = waiting.map(|p| p.id.to_string()).unwrap_or_default();
                            let days = waiting.map_or(0, |p| p.days);
                            let mb = waiting.and_then(|p| p.cap).map_or(DEFAULT_MB, |cap| cap / MB);
                            Pause::Budget { until, peer, days, mb }
                        }
                        None if signed_out(why) => Pause::SignIn,
                        None => {
                            slot.tries += 1;
                            let wait = (RETRY_FIRST << (slot.tries - 1).min(5)).min(RETRY_MOST);
                            Pause::Server { until: now + wait, tries: slot.tries }
                        }
                    };
                    if let Pause::Budget { until, .. } | Pause::Server { until, .. } = &pause {
                        retry = Some(*until);
                    }
                    Some(Ended::Paused { pause, at, of, bytes: (run.done_bytes, run.bytes) })
                }
            },
            sync::End::Halted(halt) => match halt {
                sync::Halt::Stopped => Some(Ended::Stopped { at: 0, of }),
                sync::Halt::Fit(fit) => Some(Ended::Fit(*fit)),
                sync::Halt::Server(why) if signed_out(why) => {
                    let bytes = (run.done_bytes, run.bytes);
                    Some(Ended::Paused { pause: Pause::SignIn, at, of, bytes })
                }
                sync::Halt::Server(_) => {
                    slot.tries += 1;
                    let wait = (RETRY_FIRST << (slot.tries - 1).min(5)).min(RETRY_MOST);
                    retry = Some(now + wait);
                    let pause = Pause::Server { until: now + wait, tries: slot.tries };
                    Some(Ended::Paused { pause, at, of, bytes: (run.done_bytes, run.bytes) })
                }
                sync::Halt::Card(Stop::Unanswered(guards)) => {
                    let (by, libs) = (&finished.by_library, &finished.removal_libs);
                    let elsewhere = plays_elsewhere(synced.plays.as_ref());
                    slot.view.gate = Some(gates(guards, by, libs, slot.view.facts(), elsewhere));
                    None
                }
                sync::Halt::Card(Stop::Guard(Guard::DiskCheck(_))) => {
                    slot.view.gate = Some(vec![Gate::DiskCheck]);
                    None
                }
                sync::Halt::Card(Stop::Pulled) if slot.view.out => Some(Ended::Out { at, of }),
                sync::Halt::Card(Stop::Pulled) => Some(Ended::Out { at, of }),
                sync::Halt::Card(Stop::DifferentCard) => Some(Ended::OtherCard),
                sync::Halt::Card(Stop::Card(e)) if full(e) => Some(Ended::Full { at, of }),
                sync::Halt::Card(Stop::Card(e)) if read_only(e) => Some(Ended::Locked { at, of }),
                other => Some(Ended::Failed(other.to_string())),
            },
        };
        if slot.view.out && !matches!(slot.view.ended, Some(Ended::Out { .. })) {
            slot.view.ended = Some(Ended::Out { at, of });
        }
        if matches!(slot.view.ended, Some(Ended::Done { .. })) {
            slot.tries = 0;
        }
        if let Some(until) = retry {
            // The answers it ran with, again: a pause goes on as it was.
            slot.retry = Some((until, finished_allow(&slot.view)));
        }
        // What came of it is the next look's to say (a run that ended reads
        // as in step, or what is left).
        let gone = slot.view.out;
        slot.look_again = !gone;
        // A peer only its parent's proxy reaches is asked about once
        // (clause 58): the sync went on without it.
        let ask_proxy: Vec<Gate> = synced
            .peers
            .iter()
            .filter(|p| p.status == PeerStatus::AskProxy)
            .map(|p| Gate::Proxy { peer: p.id })
            .collect();
        if !ask_proxy.is_empty() && slot.view.gate.is_none() {
            slot.view.gate = Some(ask_proxy);
        }
        // A file the listener changed stays theirs; the server's copy went
        // beside it (clause 51).
        let copies = std::mem::take(&mut slot.copies);
        let server = slot.view.server.link().map(|l| l.name.clone()).unwrap_or_default();
        let mut kept = Vec::new();
        if let sync::End::Ran(outcome) = &synced.end {
            for file in &outcome.report.edited {
                let (stem, ext) = file.rsplit_once('.').unwrap_or((file.as_str(), ""));
                let beside = |c: &&String| c.starts_with(&format!("{stem} (")) && c.ends_with(ext);
                let copy = copies.iter().find(beside);
                let copy = copy.cloned().unwrap_or_default();
                kept.push(LogItem::KeptYours { file: file.clone(), server: server.clone(), copy });
            }
        }
        if let Some(note) = note {
            self.tell(Event::Note(note));
        }
        for item in kept {
            self.tell(Event::Log { key: key.to_string(), item });
        }
        for (path, why) in synced.summary.as_ref().map(|s| s.skipped.clone()).unwrap_or_default() {
            let item = LogItem::Skipped { path, why: why.code().to_string() };
            self.tell(Event::Log { key: key.to_string(), item });
        }
        for line in &synced.notes {
            self.tell(Event::Log { key: key.to_string(), item: LogItem::Said(line.clone()) });
        }
    }
}

/// The gate a sync of `plan` stops at before it starts, past what `allow`
/// lets through (clause 58), in their order: the stronger removals gate,
/// more than 50 removals, the listener's files to adopt. The tab and the
/// command line ask the same ones; the relay's word is [`relay_ahead`].
pub(crate) fn gate_ahead(card: &CardView, plan: &Planned, allow: &Allow) -> Option<Gate> {
    let removals = plan.removals.len();
    let strong = strong_paths(&plan.guards);
    if let Some(paths) = strong
        && !allow.answers.mass_removals
    {
        // As the run's own gate counts: its paths, each library's of them.
        let facts = card.facts();
        let total = facts.map_or(0, |f| f.tracks);
        let by = facts.map(|f| f.by_library.as_slice()).unwrap_or_default();
        let by_library = half_counts(&plan.removal_libs, by);
        return Some(Gate::Half { n: paths.len(), total, by_library });
    }
    if removals > GATE_MORE_THAN && !allow.answers.removals && strong.is_none() {
        let first = plan.removals.iter().take(GATE_PATHS).cloned().collect();
        return Some(Gate::Removals { n: removals, first });
    }
    let adopt = plan.guards.iter().find_map(|g| match g {
        Guard::Adopt(paths) => Some(paths.len()),
        _ => None,
    });
    if let Some(n) = adopt.filter(|_| allow.answers.adopt.is_none()) {
        let all = card.facts().map_or(n, |f| f.music.unlisted as usize).max(n);
        return Some(Gate::Adopt { n, all });
    }
    None
}

/// A sync of `plan` reaches its server through Quick Connect's relay and is
/// big enough to say so first (clause 58).
pub(crate) fn relay_ahead(card: &CardView, plan: &Planned) -> bool {
    card.server.link().is_some_and(|l| l.relay) && plan.bytes > RELAY_WARN
}

/// Why a job or a sync that broke ended: a fault of this software's (a
/// panic in its thread), said instead of it running for ever.
pub(crate) const BROKE: &str = "the transfer stopped unexpectedly (a fault in this player): try again";

/// The threads of a card's jobs, fits, ejects and syncs, by name. Each
/// catches its own panic and ends with why ([`BROKE`]), so the player's
/// panic hook stands back there ([`crate::tui::worker::panics_are_caught`]):
/// the terminal stays as it is, under a UI that is still running.
pub(crate) const JOB_THREAD: &str = "card-job";
pub(crate) const FIT_THREAD: &str = "card-fit";
pub(crate) const EJECT_THREAD: &str = "card-eject";
pub(crate) const SYNC_THREAD: &str = "card-sync";
pub(crate) const CAUGHT_THREADS: [&str; 4] = [JOB_THREAD, FIT_THREAD, EJECT_THREAD, SYNC_THREAD];

/// `work` on a thread named `name`, one of [`CAUGHT_THREADS`].
fn spawn_caught(name: &str, work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).spawn(work).expect("a card's thread");
}

/// `work`'s answer, or the job's failure when it breaks.
fn unbroken(job: Job, work: impl FnOnce() -> JobDone) -> JobDone {
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    done.unwrap_or_else(|_| failed(job, BROKE.to_string()))
}

/// `job` failed for `why`, as that job answers.
fn failed(job: Job, why: String) -> JobDone {
    match job {
        Job::Look => JobDone::Read(Err(why)),
        Job::SetUp => JobDone::SetUp(Err(why)),
        Job::Apply => JobDone::Applied(Err(why)),
        Job::Plays => JobDone::Plays(Err(why)),
        Job::Eject => JobDone::Ejected(Err(why)),
    }
}

/// Why a job's card couldn't be opened.
pub(crate) const UNOPENED: &str = "the volume can't be opened";

/// The looks at the readers that look again at a card whose look couldn't
/// open it; the next that can't is a read that failed ([`UNOPENED`]).
const REOPENS: u32 = 3;

/// A job whose card couldn't be opened (taken out or remounted as the job
/// began): that job's own failure, with its note. A look's is no failed
/// read: the card is looked at again at the next look at the readers, a
/// few times ([`REOPENS`]).
fn unopened(job: Job) -> JobDone {
    match job {
        Job::Look => JobDone::Unopened,
        job => failed(job, UNOPENED.into()),
    }
}

/// The answers a paused sync is retried with: its take-over, if any.
fn finished_allow(view: &CardView) -> Allow {
    Allow { take_over: view.take_over, ..Allow::default() }
}

/// The card's plays that wait for a server other than the one a run
/// read: what the outbox holds of the card after the run's post, less
/// those that wait for the server read. A run stopped because the card's
/// server would change read the new one: these wait for the one it
/// leaves. None for a run that never came to the card's plays.
fn plays_elsewhere(tally: Option<&Tally>) -> usize {
    tally.map_or(0, |t| t.waiting.saturating_sub(t.due))
}

/// A sync's question from its plan's guards. `plays`: the card's plays
/// that wait for a server other than the one the sync read.
fn gates(
    guards: &[Guard],
    by_library: &[(String, usize)],
    removal_libs: &[String],
    facts: Option<&Facts>,
    plays: usize,
) -> Vec<Gate> {
    guards
        .iter()
        .filter_map(|g| match g {
            Guard::Removals { paths, strong: false } => {
                let first = paths.iter().take(GATE_PATHS).cloned().collect();
                Some(Gate::Removals { n: paths.len(), first })
            }
            Guard::Removals { paths, strong: true } => {
                let total = facts.map_or(0, |f| f.tracks);
                let by = half_counts(removal_libs, by_library);
                Some(Gate::Half { n: paths.len(), total, by_library: by })
            }
            Guard::Adopt(paths) => {
                let all = facts.map_or(paths.len(), |f| f.music.unlisted as usize);
                Some(Gate::Adopt { n: paths.len(), all: all.max(paths.len()) })
            }
            Guard::Server { rows, .. } => Some(Gate::Server { rows: *rows, plays }),
            Guard::DiskCheck(_) => Some(Gate::DiskCheck),
            Guard::Newer(_) => None,
        })
        .collect()
}

/// The stronger removals guard's paths, when the plan has one.
fn strong_paths(guards: &[Guard]) -> Option<&Vec<String>> {
    guards.iter().find_map(|g| match g {
        Guard::Removals { paths, strong: true } => Some(paths),
        _ => None,
    })
}

/// The stronger gate's count per library (clause 58): each library's
/// removals of `libs` (one a removal), and its tracks on the card.
fn half_counts(libs: &[String], by_library: &[(String, usize)]) -> Vec<(String, usize, usize)> {
    let mut by: Vec<(String, usize, usize)> = Vec::new();
    for lib in libs {
        match by.iter_mut().find(|(l, ..)| l == lib) {
            Some((_, n, _)) => *n += 1,
            None => {
                let of = by_library.iter().find(|(l, _)| l == lib).map_or(0, |(_, n)| *n);
                by.push((lib.clone(), 1, of));
            }
        }
    }
    by
}

/// Each of `paths`' library on the card, from its ledger row's server path
/// (its first part); "" for a path the ledger doesn't list.
fn libraries_of(card: &dyn CardWrite, paths: &[String]) -> Vec<String> {
    let Ok(seen) = volume::inspect(card) else { return Vec::new() };
    let Some(Ok(tags)) = seen.root.as_ref().map(|r| r.tags.as_ref()) else { return Vec::new() };
    let lib_of: std::collections::HashMap<&str, &str> = tags
        .records
        .iter()
        .filter_map(|e| {
            let ledger = e.ledger.as_ref()?;
            Some((e.path.as_str(), ledger.server_path.split('/').next().unwrap_or_default()))
        })
        .collect();
    paths.iter().map(|p| lib_of.get(p.as_str()).copied().unwrap_or_default().to_string()).collect()
}

/// A write the card refused for want of room.
fn full(e: &io::Error) -> bool {
    // ERROR_DISK_FULL on Windows, ENOSPC elsewhere.
    e.kind() == io::ErrorKind::StorageFull || matches!(e.raw_os_error(), Some(112) | Some(28))
}

/// A write the card refused as read-only (its lock switch).
fn read_only(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::ReadOnlyFilesystem
        || e.kind() == io::ErrorKind::PermissionDenied
        || e.raw_os_error() == Some(19)
}

/// The server's answer refused the saved sign-in: its 401, in the words
/// the API gives it ([`ApiError::Unauthorized`]), whether the listing met
/// it (the halt is its words) or a fetch (the run parks on them). A 403
/// never means signing in again, and no other word is taken for it.
///
/// [`ApiError::Unauthorized`]: crate::api::ApiError::Unauthorized
fn signed_out(why: &str) -> bool {
    why.contains(&crate::api::ApiError::Unauthorized.to_string())
}

/// Two volumes are the same card: one serial (a card swapped into the
/// reader has another).
fn same_volume(a: &Found, b: &Found) -> bool {
    a.volume.serial == b.volume.serial && a.volume.fs == b.volume.fs
}

/// `now`, listed at the place `was` was, by all a listing says of a card
/// but its serial: its filesystem, its size, and its label (one that came
/// as late as the serial, none before, says nothing).
fn listed_alike(was: &volume::Volume, now: &volume::Volume) -> bool {
    let size = |v: &volume::Volume| v.space.as_ref().map(|s| s.size);
    let sizes = match (size(was), size(now)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    was.fs == now.fs && sizes && (was.label.is_empty() || was.label == now.label)
}

/// The card's server for this computer (clause 3a): the saved server whose
/// key the card names, by its root's server 0, else its settings'; a new
/// card's, the session's, else the first saved. `take_over`: the settings'
/// first source is the one chosen.
pub(crate) fn server_of(facts: &Facts, servers: &[ServerLink], take_over: bool) -> Server {
    let settings = facts.state.as_ref().map(|s| &s.settings);
    let chosen = settings.and_then(|s| s.sources.iter().find(|src| !src.libraries.is_empty()));
    let key = match (take_over, chosen) {
        (true, Some(source)) => Some(source.url_key),
        _ => facts.server,
    };
    let Some(key) = key else {
        let new = servers.iter().find(|s| s.session).or_else(|| servers.first());
        return Server::New(new.cloned());
    };
    let confirmed: Vec<u64> = settings
        .and_then(|s| s.sources.iter().find(|src| src.url_key == key))
        .map(|s| s.confirmed.clone())
        .unwrap_or_default();
    let found = servers.iter().find(|s| {
        let keys = s.keys();
        keys.contains(&key) || keys.iter().any(|k| confirmed.contains(k))
    });
    match found {
        Some(link) => Server::Saved(link.clone()),
        None => Server::Unknown(facts.nickname.clone()),
    }
}

/// The keys a sync of `link` confirms into the card's source beside the
/// address it reads: its saved URL or tunnel id ([`ServerLink::saved_key`]).
fn also_of(link: Option<&ServerLink>) -> Vec<u64> {
    link.and_then(ServerLink::saved_key).into_iter().collect()
}

/// The card's server is `link` by a key other than the address it is read
/// at now (its tunnel id, or a key the card confirmed for it): the sync is
/// told it is the same server, not another one to take the card over.
fn same_server(facts: &Facts, link: Option<&ServerLink>, take_over: bool) -> bool {
    let (Some(link), Some(key)) = (link, facts.server) else { return false };
    !take_over && link.url_key() != Some(key)
        && matches!(server_of(facts, std::slice::from_ref(link), false), Server::Saved(_))
}

/// A card read as the device reads it, with nothing written.
pub(crate) fn read(card: &dyn CardWrite, cards: &Cards) -> Result<Facts, String> {
    let seen = volume::inspect(card).map_err(|e| e.to_string())?;
    let root = seen.root.as_ref().map(|r| {
        let m = &r.manifest;
        (m.header.card_id, m.header.generation, m.commit_id)
    });
    let state = State::of(&seen.state).filter(|s| root.is_some_and(|r| r.0 == s.card_id));
    let serial = card.serial().map_err(|e| e.to_string())?;
    let copied = match (&state, root) {
        (Some(state), Some((id, generation, commit))) => {
            let by_serial = state::copied(state, id, serial.as_ref()).is_some();
            by_serial || cards.diverged(id, generation, commit).is_some()
        }
        _ => false,
    };
    let records = seen.root.as_ref().and_then(|r| r.tags.as_ref().ok());
    let mut by_library: Vec<(String, usize)> = Vec::new();
    let mut tracks = 0;
    for entry in records.map(|t| t.records.as_slice()).unwrap_or_default() {
        let Some(ledger) = &entry.ledger else { continue };
        tracks += 1;
        let lib = ledger.server_path.split('/').next().unwrap_or_default();
        match by_library.iter_mut().find(|(l, _)| l == lib) {
            Some((_, n)) => *n += 1,
            None => by_library.push((lib.to_string(), 1)),
        }
    }
    let table = seen.root.as_ref().map(|r| r.manifest.server_table());
    let zero = table.as_ref().map(|t| t.root).filter(|s| s.url_key != 0 && tracks > 0);
    let server = zero.map(|s| s.url_key).or_else(|| {
        let sources = &state.as_ref()?.settings.sources;
        sources.iter().find(|s| !s.libraries.is_empty()).or(sources.first()).map(|s| s.url_key)
    });
    let nickname = state
        .as_ref()
        .and_then(|s| s.settings.sources.iter().find(|src| Some(src.url_key) == server))
        .map(|s| s.nickname.clone())
        .unwrap_or_default();
    let set = state.as_ref().and_then(|s| {
        let set = s.set.as_ref()?;
        Some((set.slot_of(s.card_id)? + 1, set.cards.len()))
    });
    // The card format a newer writer left: its contract files' major, from
    // their first 6 bytes (2.4.5's check reads no more).
    let newer_major = seen
        .newer
        .iter()
        .filter(|name| volume::contract_named(name))
        .filter_map(|name| card.read_at(&format!("/.mstream/{name}"), 0, 6).ok())
        .filter(|head| container::unknown_major(head))
        .map(|head| u16::from_le_bytes([head[4], head[5]]))
        .max();
    Ok(Facts {
        root,
        committed: seen.root.as_ref().map(|r| u64::from(r.manifest.commit_time)),
        tracks,
        by_library,
        newer: seen.newer.clone(),
        newer_major,
        check: seen.root.as_ref().is_some_and(|r| r.twice) || seen.state.twice || seen.resume.twice,
        pending: seen.pending.is_some(),
        music: seen.music,
        device: seen.device.clone(),
        server,
        nickname,
        copied,
        set,
        producer: seen.root.as_ref().map(|r| r.manifest.producer.clone()).unwrap_or_default(),
        state,
    })
}

/// A dry run of the card's sync: what the next sync would do (clause 46).
fn dry_run(
    card: &dyn CardWrite,
    home: &dyn Home,
    link: &ServerLink,
    ask: &sync::Ask,
    space: Option<Space>,
) -> Next {
    let now = home.now();
    let client = match link.client() {
        Ok(client) => Arc::new(client),
        Err(why) => return Next::Unreached { asked: now, why },
    };
    // The look reads no peer: their listings spend their day.
    let ask = sync::Ask { dry_run: true, peers: Some(Vec::new()), stop: None, ..ask.clone() };
    let fed = match home.federation(Vec::new()) {
        Ok(fed) => fed,
        Err(why) => return Next::Refused(why),
    };
    let (mut cards, mut envs) = (home.cards(), home.envs());
    let (plays, reached) = (home.plays(), link.reached());
    let envs = &mut *envs;
    let (quiet, cards) = (&mut |_| {}, &mut cards);
    let asked = client.clone();
    let synced = sync::sync(card, space, client, reached, &ask, cards, plays, &fed, envs, quiet);
    let mut next = planned(&synced, now);
    // A server that refuses the sign-in was asked nothing of the card: the
    // plays that wait for it are counted off the card and this computer's
    // outbox, by a look that only reads and asks no server.
    if let Next::SignIn { plays } = &mut next {
        *plays = history::plays_of(card, &asked, true, home.plays(), now).0.due;
    }
    // The stronger gate counts by library, before the sync as after it.
    if let Next::Plan(plan) = &mut next
        && let Some(paths) = strong_paths(&plan.guards)
    {
        plan.removal_libs = libraries_of(card, paths);
    }
    next
}

/// A dry run's answer, as the Card view counts it.
fn planned(synced: &sync::Synced, now: u64) -> Next {
    match &synced.end {
        sync::End::Halted(sync::Halt::Server(why)) if signed_out(why) => Next::SignIn { plays: 0 },
        sync::End::Halted(sync::Halt::Server(why)) => {
            Next::Unreached { asked: now, why: why.clone() }
        }
        // Another run of this process holds the card: a dry run never holds
        // it, nor is refused for it; the card is still to be asked.
        sync::End::Halted(sync::Halt::Card(Stop::Busy)) => Next::Asking,
        sync::End::Halted(halt) if synced.summary.is_none() => Next::Refused(halt.to_string()),
        _ => {
            let Some(s) = &synced.summary else { return Next::Unasked };
            // The plays a sync would send: those waiting for this server.
            // Not every new play that maps: the ones *Send the plays*
            // settled are new until a sync stores the card's marks, and
            // would be counted to send again.
            let tally = synced.plays.clone();
            let plays = tally.as_ref().map_or(0, |t| t.due);
            Next::Plan(Box::new(Planned {
                asked: now,
                new: s.fetches,
                bytes: s.fetch_bytes,
                conversions: s.conversions,
                removals: s.removals.clone(),
                plays,
                tally,
                fit: s.fit,
                waves_missing: s.waves_missing,
                guards: s.guards.clone(),
                // Read off the card by the dry run that asked.
                removal_libs: Vec::new(),
                unchanged: s.listed == sync::Listed::NotModified,
                offered: s.offered.clone(),
                totals: s.totals.clone(),
                ask_proxy: s
                    .peers
                    .iter()
                    .filter(|p| p.status == PeerStatus::AskProxy)
                    .map(|p| p.id)
                    .collect(),
                hidden: s.peers.iter().fold(s.hidden.clone(), |mut all, p| {
                    all.add(&p.hidden);
                    all
                }),
            }))
        }
    }
}

/// Writes the sheet's settings to the card's `state.json` (clauses 47, 48):
/// false when the libraries, the server or the peers chosen had no key to be
/// kept by (no server saved here answers the card) and weren't written.
fn store(
    card: &dyn CardWrite,
    home: &dyn Home,
    picked: &Expect,
    want: &Want,
    link: Option<&ServerLink>,
) -> Result<bool, String> {
    // The key of the address the server is read at; when it can't be
    // reached now (Quick Connect on the command line, a tunnel down), the
    // key it was saved under, which a sync or these settings confirmed into
    // the card's source. Not saved only with no server to key them by.
    let url_key = link.and_then(|l| l.url_key().or_else(|| l.saved_key()));
    let keyed = want.libraries.is_some() || !want.peers.is_empty() || want.budget_mb.is_some();
    let all = url_key.is_some() || !keyed;
    let name = want.name.trim().to_string();
    let mut change = |state: &mut State| {
        if !name.is_empty() && state::label_fault(&name).is_none() {
            state.label = name.clone();
        }
        let s = &mut state.settings;
        s.conversion.convert = want.convert;
        s.conversion.codec = want.codec;
        s.conversion.bitrate = want.bitrate;
        s.removal = want.removal;
        s.covers = want.covers;
        s.auto_dj = want.auto_dj;
        s.for_someone_else = want.for_someone_else;
        if let Some(key) = url_key {
            // Its tunnel id first, then its source (the confirm may make one
            // source of two, the card's selection the one kept).
            if let Some(saved) = link.and_then(ServerLink::saved_key).filter(|saved| *saved != key) {
                s.confirm(key, saved);
            }
            let source = s.source(key);
            if let Some(link) = link {
                source.nickname = link.name.clone();
            }
            if let Some(libraries) = &want.libraries {
                source.libraries = libraries.clone();
            }
            // The chosen server first: it is the one the card is filled from.
            if let Some(at) = s.sources.iter().position(|src| src.url_key == key) {
                let chosen = s.sources.remove(at);
                s.sources.insert(0, chosen);
            }
            for (id, libraries) in &want.peers {
                s.peer_source(&[key], *id).libraries = libraries.clone();
            }
        }
    };
    let mut envs = home.envs();
    let stored = setup::store_as(card, picked, &mut change, home.plays(), &mut *envs, &mut |_| {});
    stored.map_err(|stop| stop.to_string())?;
    // The peers' daily budget lives on this computer.
    if let (Some(mb), Some(key)) = (want.budget_mb, url_key) {
        let budget = Budget::system()?;
        budget.with(|book| {
            for (id, _) in &want.peers {
                book.set_limit(PeerKey { parent_key: key, peer_id: *id }, Some(mb));
            }
        })?;
    }
    Ok(all)
}

/// The card a job opened is the one the listener picked ([`Worker::picked`]):
/// its serial (read as a session's start reads it), and its root's card id
/// once one was read. A job that writes checks it in its session; this is
/// for one that only reads.
fn is_picked(card: &dyn CardWrite, picked: &Expect) -> Result<(), String> {
    let serial = serial_read(card, picked.serial.as_ref()).map_err(|_| Stop::Pulled.to_string())?;
    let seen = volume::inspect(card).map_err(|_| Stop::Pulled.to_string())?;
    let root = seen.root.as_ref().map(|r| (r.manifest.header.card_id, r.manifest.commit_id));
    let (card_id, commit_id) = root.unwrap_or_default();
    picked.picked(serial.as_ref(), card_id, commit_id).map_err(|stop| stop.to_string())
}

/// What a job changed of `cards.json` (`before` to `after`), made to what
/// it holds now.
fn keep_cards(home: &dyn Home, before: &Cards, after: &Cards) -> Result<(), String> {
    home.update_cards(&mut |now| after.rebase(before, now))
}

/// What a sync runs on: the card's volume, the computer, the card's
/// server, and what was read off the card.
#[derive(Clone, Copy)]
struct Card<'a> {
    found: &'a Found,
    volumes: &'a dyn Volumes,
    home: &'a dyn Home,
    link: &'a ServerLink,
    facts: &'a Facts,
    /// The card as the listener picked it ([`Worker::picked`]).
    picked: &'a Expect,
}

/// One sync, on its own thread: its progress to the worker, its end back.
fn run_sync(
    on: &Card<'_>,
    allow: &Allow,
    stop: Arc<AtomicBool>,
    accepted: Vec<PathBuf>,
    me: &Sender<In>,
    its: &SlotKey,
) -> Finished {
    let Card { found, volumes, home, link, facts, picked } = *on;
    let failed = |why: String| Finished {
        synced: None,
        why: Some(why),
        by_library: Vec::new(),
        removal_libs: Vec::new(),
        stopped: false,
    };
    // The card as it is now: another swapped in at that path is never
    // opened, and the plan's room is its free space now.
    let Some((card, now)) = volumes.open_now(found) else {
        return failed("the volume can't be opened".into());
    };
    let client = match link.client() {
        Ok(client) => Arc::new(client),
        Err(why) => return failed(why),
    };
    let fed = match home.federation(accepted) {
        Ok(fed) => fed,
        Err(why) => return failed(why),
    };
    let peers = match allow.leave_out.is_empty() {
        true => None,
        false => {
            let names = facts.state.as_ref().map(|s| s.settings.peers.clone()).unwrap_or_default();
            let kept = names.iter().filter(|p| !allow.leave_out.contains(&p.peer_id));
            Some(kept.map(|p| sync::PeerAsk { id: p.peer_id, libraries: None }).collect())
        }
    };
    let ask = sync::Ask {
        answers: Answers {
            new_servers: allow.take_over || allow.answers.new_servers,
            ..allow.answers
        },
        change: sync::Change { nickname: Some(link.name.clone()), ..sync::Change::default() },
        proxy_copies: allow.proxy_copies.clone(),
        peers,
        stop: Some(stop.clone()),
        also: also_of(Some(link)),
        same_server: same_server(facts, Some(link), allow.take_over),
        picked: picked.clone(),
        ..sync::Ask::default()
    };
    // What the run changes of cards.json, made to the file as it is at the
    // run's end: a sync of hours never writes back the copy it began with.
    let before = home.cards();
    let mut cards = before.clone();
    let mut envs = home.envs();
    let space = now.volume.space;
    let mut say = |event: RunEvent| {
        let _ = me.send(In::RunEvent(its.clone(), event));
    };
    let (plays, reached, envs) = (home.plays(), link.reached(), &mut *envs);
    let synced =
        sync::sync(&*card, space, client, reached, &ask, &mut cards, plays, &fed, envs, &mut say);
    if let sync::End::Ran(outcome) = &synced.end {
        cards.synced(outcome.card_id, &link.name, home.now());
    }
    let kept = synced.summary.as_ref().and_then(|s| s.set.as_ref()).is_some_and(|s| s.written);
    if matches!(synced.end, sync::End::Ran(_)) || kept {
        let _ = keep_cards(home, &before, &cards);
    }
    // The stronger gate counts by library: each removal's library, from the
    // card's ledger.
    let mut removal_libs = Vec::new();
    if let sync::End::Halted(sync::Halt::Card(Stop::Unanswered(guards))) = &synced.end
        && let Some(paths) = strong_paths(guards)
    {
        removal_libs = libraries_of(&*card, paths);
    }
    Finished {
        synced: Some(synced),
        why: None,
        by_library: facts.by_library.clone(),
        removal_libs,
        stopped: stop.load(Ordering::SeqCst),
    }
}

/// Cards as the worker would tell them, for the page's and the GUI's
/// tests: the design set's examples (invented names, sizes and counts).
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use crate::device::card::state::Settings;
    use crate::device::card::volume::{Bus, Clock, Disk, Fs, Serial, Table, Volume};

    /// The design's card: 63.8 GB, 41.2 used.
    pub(crate) fn space() -> Space {
        Space { size: 63_800_000_000, free: 22_600_000_000, cluster: 32 * 1024, clusters: 0 }
    }

    /// A volume at `drive` (`E:`), FAT32 on MBR unless `fs` says, in a USB
    /// reader.
    pub(crate) fn found(drive: &str, fs: Fs, table: Table) -> Found {
        let volume = Volume {
            path: format!("{drive}\\").into(),
            device: format!("vol-{drive}"),
            fs,
            table,
            label: String::new(),
            serial: Some(Serial::Fat(0x1A2B_3C4D)),
            space: Some(space()),
            read_only: false,
            utf8: Some(true),
            clock: Clock::Bias,
        };
        let disk = Disk {
            id: format!("disk-{drive}"),
            removable: true,
            bus: Bus::Usb,
            read_only: false,
            system: Vec::new(),
            others: Vec::new(),
        };
        Found::new(volume, disk)
    }

    /// Home, the session's server, at its URL key.
    pub(crate) fn home() -> ServerLink {
        ServerLink {
            id: "http://127.0.0.1:3000".into(),
            name: "Home".into(),
            base: Ok("http://127.0.0.1:3000".into()),
            token: Some("tok".into()),
            session: true,
            ..ServerLink::default()
        }
    }

    /// A card being read.
    pub(crate) fn reading(drive: &str) -> CardView {
        CardView::new(found(drive, Fs::Fat32, Table::Mbr))
    }

    /// A volume the player can't use, listed with why.
    pub(crate) fn refused(drive: &str, fs: Fs, table: Table) -> CardView {
        CardView::new(found(drive, fs, table))
    }

    /// A FAT32 card with nothing from mStream on it.
    pub(crate) fn new_card(drive: &str) -> CardView {
        let mut view = reading(drive);
        let mut facts = Facts::default();
        facts.music.present = true;
        view.read = Read::Read(Box::new(facts));
        view.server = Server::New(Some(home()));
        view
    }

    /// The design's ready card: Car music, Rock and Jazz from Home, 4,812
    /// tracks, last synced 3 days before `now`, and a plan of 12 new, 2 to
    /// remove and 37 plays.
    pub(crate) fn ready(drive: &str, now: u64) -> CardView {
        let mut view = reading(drive);
        let link = home();
        let key = link.url_key().unwrap_or(1);
        let mut state = State::new(0x5EED_C0DE_0A1B_2C3D, "Car music", None, now - 30 * 86_400);
        state.settings = Settings::defaults();
        let source = state.settings.source(key);
        source.nickname = "Home".into();
        source.libraries = vec!["Rock".into(), "Jazz".into()];
        let facts = Facts {
            state: Some(state),
            root: Some((0x5EED_C0DE_0A1B_2C3D, 42, 7)),
            committed: Some(now - 3 * 86_400),
            tracks: 4_812,
            by_library: vec![("Rock".into(), 2_904), ("Jazz".into(), 1_908)],
            device: crate::device::card::contract::device_txt::DeviceTxt::read(Some(
                b"contract=1
firmware=0.14.0
read.mpdj=2
codecs=mp3,flac,opus
history=1
",
            )),
            server: Some(key),
            nickname: "Home".into(),
            producer: "mstream-terminal 0.14.0".into(),
            ..Facts::default()
        };
        view.read = Read::Read(Box::new(facts));
        view.server = Server::Saved(link);
        let removals = vec![
            "Velvet Static/Harbour Songs/04 - Low Tide.flac".into(),
            "Velvet Static/Harbour Songs/05 - Undertow.flac".into(),
        ];
        let fit = Fit { needed: 2_000_000_000, room: 22_600_000_000, tracks: 4_822 };
        view.next = Next::Plan(Box::new(Planned {
            asked: now,
            new: 12,
            bytes: 1_900_000_000,
            removals,
            plays: 37,
            fit: Some(fit),
            offered: vec!["Rock".into(), "Jazz".into(), "Audiobooks".into(), "Live".into()],
            totals: vec![("Rock".into(), 2_904, 27_900_000_000), ("Jazz".into(), 1_908, 12_600_000_000)],
            ..Planned::default()
        }));
        view
    }

    /// The ready card syncing: 1,204 of 4,812 files, 6.1 of 21.3 GB.
    pub(crate) fn syncing(drive: &str, now: u64) -> CardView {
        let mut view = ready(drive, now);
        view.run = Some(Run {
            phase: Phase::Copying,
            files: 4_812,
            bytes: 21_300_000_000,
            done_files: 1_204,
            done_bytes: 6_100_000_000,
            now: Some("Orla Finch/Paper Boats/03 - Fold.flac".into()),
            rate: Some(12_400_000.0),
            saved: Some(now - 180),
            stopping: false,
            skipped: 0,
            started: now - 600,
            waves: (0, 0),
        });
        view
    }

    /// A card's view with `change` made to it.
    pub(crate) fn with(mut view: CardView, change: impl FnOnce(&mut CardView)) -> CardView {
        change(&mut view);
        view
    }

    /// Its facts, changed.
    pub(crate) fn facts(view: &mut CardView) -> &mut Facts {
        match &mut view.read {
            Read::Read(facts) => facts,
            _ => panic!("a card read"),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
