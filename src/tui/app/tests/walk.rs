//! A connected server's session, walked at random. The real App on one side;
//! on the other a small model of all it talks to: the worker, answering in
//! the order the real one does, five or six servers, their tunnels, their
//! tickets, and a user who goes on whatever is still out. After every step,
//! and once all of it has gone quiet, what must always hold is asserted; and
//! of every failure, that it ends the wait it answers and no other.
//!
//! A run is a list of [`Step`]s dealt from a seed, and nothing else in it is
//! chance: one that fails is cut down to the steps it needs and printed.
//! `MSTREAM_WALKS=100000` deals that many runs; `MSTREAM_WALK_SEED=7` that
//! one; `MSTREAM_WALK_ALL=1` goes on past a failure and tells the shortest of
//! each kind.
//!
//! Some faults are older than what this was written to prove, and are kept
//! out of its way until they are mended (`MSTREAM_WALK_STRICT=1` lets them
//! in):
//! - A tunnel closed says nothing of which dial it closed: the word of the
//!   last one ends the wait for the next ([`World::land`]).
//! - A peer whose handshake refuses every ticket has its parent asked for
//!   another at every tick ([`World::access`]).
//! - A refused dial counts against the ticket in hand, though a newer one may
//!   have come since it dialled ([`World::land`]).
//! - A parent whose clock runs behind hands out the same ageing ticket, and is
//!   asked again as soon as it has ([`World::access`]).
//! - A 401 to no token at all says nothing of whose it is, and ends whatever
//!   session is up. So a server that asks for no sign-in never comes to ask for
//!   one ([`World::step`]).
//! - A parent that takes its own sign-in no longer renews no ticket, and while
//!   its peer is read over the peer's tunnel nobody is asked to sign in at the
//!   parent again: nothing the session asks is answered until its server is
//!   left and picked again ([`World::stranded`]).

use super::*;
use crate::api::types::{Album, DirectAnswer, MOOD_TAGS, MoodFilter, Ping, SearchGroup};
use crate::clock::Instant;
use crate::tui::worker::{PlaylistVerb, named, playlist_verb_event, unasked};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// One of the servers there are. A connected one has its parent, and the row
/// it is there.
struct Site {
    name: &'static str,
    id: String,
    parent: Option<(usize, i64)>,
    up: bool,
    /// The tokens it takes: its own sign-ins, or the guests' of a peer.
    takes: BTreeSet<String>,
    /// The tokens it has said no to, at its wall or at the handshake.
    refused: BTreeSet<String>,
    /// Takes no guest at all, whatever ticket its parent hands out.
    closed: bool,
    /// What its parent answers when asked for direct access to it.
    grants: Grants,
    /// The ticket its parent handed out last, and when.
    minted: Option<(crate::api::types::DirectTicket, Instant)>,
    /// The next ticket is one near its end already.
    brief: bool,
    made: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Grants {
    Anew,
    Same,
    Denied,
    Failed,
}

/// Everything that can happen next. The numbers pick among what there is.
#[derive(Debug, Clone, Copy)]
enum Step {
    // The user.
    Switch(usize),
    Folder(usize),
    /// A folder shown from another room.
    Jump(usize),
    Back,
    Albums,
    /// The Albums opened from the session's own copy of them.
    Wall,
    Moods(usize),
    Album,
    Search(usize),
    Found,
    Again,
    SignIn,
    Queue,
    Unqueue,
    Copies,
    /// A playlist given a name that is taken.
    Rename,
    Paste,
    PutAway,
    // The worker and the wire.
    Land,
    Change,
    Dial(usize, bool),
    Serve(usize),
    Answer(usize),
    /// One read fails, whatever its server does.
    Fails(usize),
    /// The player refuses a seek: a failure that is no ask's.
    Seek,
    // What goes on out there.
    Up(usize, bool),
    SignedOut(usize),
    Refuses(usize),
    Closed(usize, bool),
    Granting(usize, Grants),
    Brief(usize),
    Wait(u64),
    /// All that is out answered, for a few seconds.
    Settle,
}

impl Step {
    fn is_a_press(self) -> bool {
        use Step::*;
        matches!(
            self,
            Switch(_)
                | Folder(_)
                | Jump(_)
                | Back
                | Albums
                | Wall
                | Moods(_)
                | Album
                | Search(_)
                | Found
                | Again
                | SignIn
                | Queue
                | Unqueue
                | Copies
                | Rename
                | Paste
        )
    }
}

/// Whom a client is aimed at, and with what.
#[derive(Debug, Clone)]
struct Caller {
    base: String,
    token: Option<String>,
    peer: Option<i64>,
    local: Option<String>,
}

enum No {
    Refused(usize),
    Down,
}

/// An event on its way to the App; for a 401, who said it and to which token.
struct Said {
    event: Event,
    refused: Option<(usize, Option<String>)>,
}

struct Asked {
    caller: Option<Caller>,
    cmd: ApiCmd,
    said: Option<Said>,
}

struct Tunnel {
    port: u16,
    credential: String,
    status: crate::quickconnect::TunnelStatus,
}

/// What a Connect or a sign-in has opened, by what its Connected said.
struct Opened {
    server: String,
    id: String,
    token: Option<String>,
    caller: Caller,
}

/// The window's sign-in form, as `gui::servers` keeps it for a session: whose
/// account it is for, and whether what was typed there is out.
struct Form {
    account: String,
    submitting: bool,
}

/// A room's columns, the rows on screen last, and its cursor.
type Room = (Vec<Vec<String>>, Option<usize>);

/// What a failure is to leave as it is, but for the wait it answers.
#[derive(Debug, PartialEq)]
struct Standing {
    waits: [(&'static str, bool); 11],
    /// By [`ASKING_ROOMS`]' order.
    rooms: [Room; 3],
    path: String,
    /// The views the two stacks are at, and the ones behind those.
    library: (LibraryNode, Option<LibraryNode>),
    search: (SearchNode, Option<SearchNode>),
    said: Option<(MessageKind, String)>,
    /// Where Files is again if the folder on its way does not come, and which
    /// list the Library has again if the mood's does not.
    folder_left: Option<(String, Room)>,
    list_left: Option<LibraryNode>,
}

#[derive(Default)]
struct Slot {
    tunnel: Option<Tunnel>,
    /// The number of its dial that is out.
    dialling: Option<u64>,
}

struct World {
    app: App,
    form: Option<Form>,
    began: Instant,
    now: Instant,
    sites: Vec<Site>,
    /// The worker's side, as `worker::api_loop` keeps it: the session's
    /// client, the change on its way and what waits behind it, the reads out,
    /// the tunnels and their dials, and the events not yet taken.
    client: Option<Caller>,
    whose: Option<String>,
    /// In the order the App is told of it, until it takes one.
    opened: Vec<Opened>,
    changing: Option<ApiCmd>,
    held: VecDeque<ApiCmd>,
    reads: Vec<Asked>,
    slots: BTreeMap<String, Slot>,
    dials: Vec<(u64, String, String)>,
    /// How many dials were made: each has a number, as the worker's have.
    dialled: u64,
    /// What pasted codes have asked, beside all that the session does.
    codes: Vec<(u64, ApiCmd)>,
    out: VecDeque<Said>,
    /// Which site each loopback port was last handed to.
    ports: BTreeMap<u16, usize>,
    places: BTreeMap<usize, String>,
    picked: usize,
    /// The window's form is up, with a code pasted: its server is dialled, or
    /// being connected, and the App knows of neither. And how many were pasted:
    /// what is said to one goes by its number.
    pasted: bool,
    pastes: u64,
    /// What the rooms asked since a press or an answer, and the token the
    /// last ask went with, where it is the one the App had.
    asks: [u32; 3],
    asked_with: [Option<Option<String>>; 3],
    /// What each room of the session asked last, which is what it waits for
    /// where it waits. And whether Files is to show the folder it asked for,
    /// once that comes: until they go on, or the ask is refused or fails.
    newest: [Option<ApiCmd>; 3],
    pressed: bool,
    /// The asks of the parents, the moves and the lookups of a page's marks,
    /// since the quiet began.
    renewals: u32,
    moves: u32,
    lookups: u32,
    strict: bool,
    /// All that was said, once a run is known to fail: it takes most of a
    /// run's time to write.
    log: Option<Vec<String>>,
    fault: Option<String>,
}

const NAMES: [&str; 6] = ["office", "attic", "nas", "loft", "barn", "shed"];
const WORDS: [&str; 2] = ["moon", "light"];
const FIRST_PORT: u16 = 5000;
/// The server that the pasted pairing code is for.
const PAIRED: usize = 4;
/// The code of the other server there is one of, the office, and its name.
static OFFICE_CODE: std::sync::LazyLock<(String, String)> = std::sync::LazyLock::new(|| crate::quickconnect::testing::code_for(9));

impl World {
    fn new() -> World {
        let now = Instant::now() + secs(100_000);
        let barn = crate::quickconnect::testing::sample_id();
        let own = |name: &'static str, id: &str| Site {
            name,
            id: id.into(),
            parent: None,
            up: true,
            takes: [format!("{name}-login-0")].into(),
            refused: BTreeSet::new(),
            closed: false,
            grants: Grants::Anew,
            minted: None,
            brief: false,
            made: 0,
        };
        let peer = |name: &'static str, parent: usize, parent_id: &str, row: i64| Site {
            parent: Some((parent, row)),
            takes: BTreeSet::new(),
            ..own(name, &crate::config::peer_identity(parent_id, row))
        };
        let sites = vec![
            own("office", &OFFICE_CODE.1),
            own("attic", ATTIC),
            peer("nas", 1, ATTIC, 3),
            peer("loft", 1, ATTIC, 4),
            own("barn", &barn),
            peer("shed", 4, &barn, 3),
        ];
        let mut app = App::new(None, None, None);
        app.servers = sites
            .iter()
            .map(|site| KnownServer {
                id: site.id.clone(),
                name: site.name.into(),
                token: site.parent.is_none().then(|| format!("{}-login-0", site.name)),
                username: Some("paul".into()),
                self_signed: false,
                peer: site.parent.map(|(parent, row)| (sites[parent].id.clone(), row)),
                pairing: match site.name {
                    "office" => Some(OFFICE_CODE.0.clone()),
                    "barn" => Some(crate::quickconnect::testing::sample_code()),
                    _ => None,
                },
                dj: Default::default(),
            })
            .collect();
        World {
            app,
            form: None,
            began: now,
            now,
            sites,
            client: None,
            whose: None,
            opened: Vec::new(),
            changing: None,
            held: VecDeque::new(),
            reads: Vec::new(),
            slots: BTreeMap::new(),
            dials: Vec::new(),
            dialled: 0,
            codes: Vec::new(),
            out: VecDeque::new(),
            ports: BTreeMap::new(),
            places: BTreeMap::new(),
            picked: 0,
            pasted: false,
            pastes: 0,
            asks: [0; 3],
            asked_with: [None, None, None],
            newest: [None, None, None],
            pressed: false,
            renewals: 0,
            moves: 0,
            lookups: 0,
            strict: std::env::var("MSTREAM_WALK_STRICT").is_ok(),
            log: None,
            fault: None,
        }
    }

    fn fail(&mut self, kind: &str, what: impl std::fmt::Display) {
        if self.fault.is_none() {
            self.fault = Some(format!("{kind}: {what}"));
        }
    }

    /// A line of the log, no longer than it needs to be.
    fn tell(&mut self, line: impl FnOnce() -> String) {
        if let Some(log) = &mut self.log {
            log.push(line().chars().take(260).collect());
        }
    }

    // ── The servers ─────────────────────────────────────────────────────────

    /// Whose address `base` is, or was, a tunnel's once it has been let go.
    fn owner(&self, base: &str) -> Option<usize> {
        let base = base.trim_end_matches('/');
        match base.strip_prefix("http://127.0.0.1:") {
            Some(port) => self.ports.get(&port.parse().ok()?).copied(),
            None => self.sites.iter().position(|site| site.id == base),
        }
    }

    fn site(&self, id: &str) -> Option<usize> {
        self.sites.iter().position(|site| site.id == id)
    }

    /// The own server whose sign-in a session on `site` rides on.
    fn own(&self, site: usize) -> usize {
        self.sites[site].parent.map_or(site, |(parent, _)| parent)
    }

    /// The site a request of `caller`'s gets to. A bridge drops what comes
    /// without its own loopback token.
    fn reached(&self, caller: &Caller) -> Option<usize> {
        let at = self.owner(&caller.base)?;
        let Some(port) = caller.base.trim_end_matches('/').strip_prefix("http://127.0.0.1:") else { return Some(at) };
        let port: u16 = port.parse().unwrap();
        let up = self.slots.values().filter_map(|slot| slot.tunnel.as_ref()).any(|tunnel| {
            tunnel.port == port && tunnel.status == crate::quickconnect::TunnelStatus::Connected
        });
        (up && caller.local == Some(format!("lt-{port}-{}", self.sites[at].name))).then_some(at)
    }

    /// What is wrong with it, where that site is not to see its token. Each
    /// token is called by the server it is for.
    fn astray(&self, caller: &Caller) -> Option<&'static str> {
        let site = &self.sites[self.reached(caller)?];
        let token = caller.token.as_deref().unwrap_or_default();
        if site.parent.is_some() && !token.starts_with("guest-") {
            return Some("another operator's server was sent a sign-in");
        }
        let own = token.is_empty() || token.trim_start_matches("guest-").starts_with(site.name);
        (!own).then_some("a server was sent another's token")
    }

    /// One request of `caller`'s, answered by the site it reaches.
    fn ask(&mut self, caller: &Caller) -> Result<usize, No> {
        let at = self.reached(caller).filter(|at| self.sites[*at].up).ok_or(No::Down)?;
        if let Some(wrong) = self.astray(caller) {
            self.fail(wrong, format!("{caller:?}"));
        }
        let token = caller.token.clone().unwrap_or_default();
        if !self.sites[at].takes.contains(&token) {
            self.sites[at].refused.insert(token);
            return Err(No::Refused(at));
        }
        match caller.peer {
            None => Ok(at),
            Some(row) => {
                let peer = self.sites.iter().position(|site| site.parent == Some((at, row))).ok_or(No::Down)?;
                if self.sites[peer].up { Ok(peer) } else { Err(No::Down) }
            }
        }
    }

    fn ping(&self, site: usize) -> Box<Ping> {
        let parent = self.sites.iter().any(|other| other.parent.is_some_and(|(of, _)| of == site));
        Box::new(Ping {
            vpaths: vec!["music".into()],
            federation_browse: parent,
            federation_direct: parent,
            discovery_plugins: parent,
            ..Default::default()
        })
    }

    /// The parent's word on direct access to one of its peers, as mStream
    /// has it: the ticket in its keeping again, unless a new one is wanted or
    /// that one is near its end, and none made within five seconds of the
    /// last.
    fn access(&mut self, parent: &str, id: i64, refresh: bool, caller: &Caller) -> DirectAnswer {
        match self.ask(caller) {
            Ok(_) => {}
            Err(No::Refused(_)) => return DirectAnswer::SignedOut,
            Err(No::Down) => return DirectAnswer::Failed("no answer".into()),
        }
        let at = self.site(&crate::config::peer_identity(parent, id)).expect("a peer there is");
        let (now, strict) = (self.now, self.strict);
        let site = &mut self.sites[at];
        let stale = |ticket| ticket_stale(ticket, std::time::SystemTime::now());
        match site.grants {
            Grants::Denied => return DirectAnswer::Denied("not over there".into()),
            Grants::Failed => return DirectAnswer::Failed("502 Bad Gateway".into()),
            Grants::Same if site.minted.as_ref().is_some_and(|(ticket, _)| strict || !stale(ticket)) => {}
            _ => {
                let due = site.minted.as_ref().is_none_or(|(ticket, made)| {
                    let gap = secs(if stale(ticket) && !strict { 0 } else if site.closed && !strict { 60 } else { 5 });
                    (refresh || stale(ticket)) && now.duration_since(*made) >= gap
                });
                if due {
                    site.made += 1;
                    let (ago, left) = if std::mem::take(&mut site.brief) { (80_000, 6_400) } else { (60, 86_340) };
                    let ticket = guest(&format!("{}{}", site.name, site.made), ago, left);
                    if !site.closed {
                        site.takes.insert(ticket.guest_token.clone());
                    }
                    site.minted = Some((ticket, now));
                }
            }
        }
        DirectAnswer::Granted(site.minted.as_ref().expect("minted by now").0.clone())
    }

    // ── The worker ──────────────────────────────────────────────────────────

    fn take(&mut self, cmd: ApiCmd) {
        match cmd {
            ApiCmd::TunnelOpen { id, credential } => {
                let slot = self.slots.entry(id.clone()).or_default();
                if let Some(tunnel) = &slot.tunnel {
                    let port = tunnel.port;
                    self.say(self.tunnel_up(id, port));
                } else if slot.dialling.is_none() {
                    self.dialled += 1;
                    slot.dialling = Some(self.dialled);
                    self.dials.push((self.dialled, id, credential.reveal().to_string()));
                }
            }
            ApiCmd::TunnelClose { id } => {
                self.slots.remove(&id);
                self.say(Event::TunnelClosed { id });
            }
            ApiCmd::TunnelCredential { id, credential } => {
                match self.slots.get_mut(&id).and_then(|slot| slot.tunnel.as_mut()) {
                    Some(tunnel) => {
                        tunnel.credential = credential.reveal().to_string();
                        // It dials again at once, and what comes of that is
                        // told, though it be refused again (`worker::news`).
                        if tunnel.status == crate::quickconnect::TunnelStatus::Rejected {
                            tunnel.status = crate::quickconnect::TunnelStatus::Reconnecting;
                            self.redial(&id);
                        }
                    }
                    None => self.say(Event::TunnelFailed { id, rejected: false, why: "no open tunnel to update".into() }),
                }
            }
            ApiCmd::ArtWithdraw { .. } => {}
            ApiCmd::Dial { dial, ask } => self.codes.push((dial, *ask)),
            // It asks nobody: only what is on its way before it takes its time.
            ApiCmd::Seat { server, identity, token } if self.changing.is_none() => self.seat(&server, identity, &token),
            cmd if crate::tui::worker::rides_session(&cmd) && self.changing.is_some() => self.held.push_back(cmd),
            cmd if crate::tui::worker::is_connection_change(&cmd) => self.changing = Some(cmd),
            cmd => {
                // Asked before the App heard of a move that had been made.
                if let Some(room) = room_asking(&cmd)
                    && self.asked_with[room] != self.client.as_ref().map(|client| client.token.clone())
                {
                    self.asked_with[room] = None;
                }
                self.reads.push(Asked { caller: self.client.clone(), cmd, said: None });
            }
        }
    }

    fn say(&mut self, event: Event) {
        self.out.push_back(Said { event, refused: None });
    }

    fn tunnel_up(&self, id: String, port: u16) -> Event {
        let name = self.sites[self.site(&id).expect("a site's")].name;
        Event::TunnelUp { id, local_url: format!("http://127.0.0.1:{port}"), local_token: format!("lt-{port}-{name}") }
    }

    /// Whether the site at the far end of `id`'s tunnel answers the dial, and
    /// takes the credential.
    fn handshake(&mut self, id: &str, credential: &str) -> Result<usize, bool> {
        let at = self.site(id).expect("a site's");
        let site = &mut self.sites[at];
        if !site.up {
            return Err(false);
        }
        if site.parent.is_none() {
            return Ok(at);
        }
        let token = credential.replace("mstrfedg1:", "guest-");
        if site.takes.contains(&token) {
            return Ok(at);
        }
        site.refused.insert(token);
        Err(true)
    }

    /// A running tunnel dials again on its own port, and what the sampler
    /// then sees of it.
    fn redial(&mut self, id: &str) {
        use crate::quickconnect::TunnelStatus;
        let Some(credential) = self.slots.get(id).and_then(|slot| slot.tunnel.as_ref()).map(|t| t.credential.clone())
        else {
            return;
        };
        let status = match self.handshake(id, &credential) {
            Ok(_) => TunnelStatus::Connected,
            Err(true) => TunnelStatus::Rejected,
            Err(false) => TunnelStatus::Reconnecting,
        };
        let tunnel = self.slots.get_mut(id).and_then(|slot| slot.tunnel.as_mut()).expect("running");
        if tunnel.status != status {
            tunnel.status = status;
            self.say(Event::TunnelStatus { id: id.into(), status });
        }
    }

    fn dial(&mut self, n: usize, reuse: bool) {
        let all = self.dials.len() + self.codes.len();
        if all == 0 {
            return;
        }
        let n = n % all;
        if let Some(n) = n.checked_sub(self.dials.len()) {
            let (dial, ask) = self.codes.remove(n);
            let answer = Box::new(self.connect(ask));
            return self.say(Event::Dialled { dial, answer });
        }
        let (number, id, credential) = self.dials.remove(n);
        let came = self.handshake(&id, &credential);
        // Let go meanwhile, and asked for again since or not: it says nothing
        // of the next one's, and leaves that alone (`worker::dial_over`).
        if self.slots.get(&id).is_none_or(|slot| slot.dialling != Some(number)) {
            return;
        }
        match came {
            Ok(at) => {
                let open: Vec<u16> = self.slots.values().filter_map(|s| s.tunnel.as_ref()).map(|t| t.port).collect();
                let free = self.ports.keys().copied().find(|port| reuse && !open.contains(port));
                let port = free.unwrap_or(FIRST_PORT + self.ports.len() as u16);
                self.ports.insert(port, at);
                let status = crate::quickconnect::TunnelStatus::Connected;
                self.slots.insert(id.clone(), Slot { tunnel: Some(Tunnel { port, credential, status }), dialling: None });
                self.say(self.tunnel_up(id, port));
            }
            Err(rejected) => {
                self.slots.remove(&id);
                self.say(Event::TunnelFailed { id, rejected, why: "no such luck".into() });
            }
        }
    }

    /// What comes of a Connect or a sign-in. What it has opened is kept until
    /// the App takes it.
    fn connect(&mut self, ask: ApiCmd) -> Event {
        let (caller, identity, username) = match ask {
            ApiCmd::Connect { server, identity, token, peer, local_token, .. } => {
                (Caller { base: server, token, peer, local: local_token }, identity, None)
            }
            ApiCmd::Login { server, identity, peer, local_token, .. } => {
                let at = self.owner(&server).expect("a site's");
                let site = &mut self.sites[at];
                site.made += 1;
                let token = format!("{}-login-{}", site.name, site.made);
                site.takes.insert(token.clone());
                (Caller { base: server, token: Some(token), peer, local: local_token }, identity, Some("paul".to_string()))
            }
            other => unreachable!("no Connect: {other:?}"),
        };
        let site = match self.ask(&caller) {
            Ok(site) => site,
            Err(No::Refused(_)) if username.is_none() => {
                let id = browsed_as(identity, caller.peer);
                return Event::NeedsLogin { server: caller.base, id, token: caller.token };
            }
            Err(_) => return connect_failed(identity, caller.peer),
        };
        let (server, id, token) = (caller.base.clone(), browsed_as(identity, caller.peer), caller.token.clone());
        self.opened.push(Opened { server: server.clone(), id: id.clone(), token: token.clone(), caller });
        Event::Connected { server, id, username, token, ping: self.ping(site) }
    }

    /// The App has taken what was opened as this (`worker::SessionSlot::seat`).
    fn seat(&mut self, server: &str, id: String, token: &Option<String>) {
        let at = self.opened.iter().position(|one| one.server == server && one.id == id && one.token == *token);
        if at.is_none() {
            self.fail("the App took what nobody opened", format!("{id} at {server}"));
        }
        self.client = at.and_then(|at| self.opened.drain(..=at).next_back()).map(|taken| taken.caller);
        self.whose = Some(id);
    }

    /// The change at the front made, its event out, and what waited behind
    /// it handed on, up to the next.
    fn change(&mut self) {
        let Some(cmd) = self.changing.take() else { return };
        let event = match cmd {
            ApiCmd::Connect { .. } | ApiCmd::Login { .. } => {
                let event = self.connect(cmd);
                // The session's own is its client at once.
                if let (Event::Connected { id, .. }, Some(opened)) = (&event, self.opened.last()) {
                    (self.client, self.whose) = (Some(opened.caller.clone()), Some(id.clone()));
                }
                event
            }
            ApiCmd::Retarget { identity, session, .. } if self.whose.as_ref() != Some(&session) => {
                Event::RetargetFailed { identity, why: "another server was connected first".into(), refused: None }
            }
            ApiCmd::Retarget { identity, server, token, peer, local_token, .. } => {
                let caller = Caller { base: server.clone(), token: token.clone(), peer, local: local_token };
                match self.ask(&caller) {
                    Ok(_) => {
                        self.client = Some(caller);
                        Event::Retargeted { identity, server, token }
                    }
                    Err(No::Refused(_)) => Event::RetargetFailed { identity, why: "401".into(), refused: token },
                    Err(No::Down) => Event::RetargetFailed { identity, why: "no answer".into(), refused: None },
                }
            }
            other => unreachable!("no change: {other:?}"),
        };
        self.say(event);
        while self.changing.is_none()
            && let Some(cmd) = self.held.pop_front()
        {
            self.take(cmd);
        }
    }

    /// What comes back for one read, decided now. Every row a site gives is
    /// called by its name, and by the place or the words asked for.
    fn answer(&mut self, caller: Option<&Caller>, cmd: &ApiCmd) -> Said {
        let caller = match cmd {
            ApiCmd::DirectAccess { reach, .. } => Some(Caller::of(reach)),
            cmd => cmd.reach().map(Caller::of).or_else(|| caller.cloned()),
        };
        let Some(caller) = caller else {
            return Said { event: named(unasked(cmd.clone()), cmd.clone()), refused: None };
        };
        if let ApiCmd::DirectAccess { parent, id, refresh, .. } = cmd {
            let answer = self.access(parent, *id, *refresh, &caller);
            return Said { event: Event::DirectAccess { parent: parent.clone(), id: *id, answer }, refused: None };
        }
        let site = match self.ask(&caller) {
            Ok(site) => site,
            Err(No::Down) => return Said { event: failed(cmd, "could not reach server"), refused: None },
            Err(No::Refused(at)) => {
                // An album's credit says itself which token was refused; two
                // never say that they were.
                let quiet = matches!(cmd, ApiCmd::FederationPeers { .. } | ApiCmd::OwnPing { .. } | ApiCmd::AlbumCredit { .. });
                let event = match cmd {
                    ApiCmd::AlbumCredit { seq, generation, .. } => {
                        Event::AlbumCredit { seq: *seq, generation: *generation, rows: None, refused: caller.token.clone() }
                    }
                    _ if quiet => failed(cmd, "401"),
                    _ => Event::Unauthorized { token: caller.token.clone() },
                };
                let refused = (!quiet).then_some((at, caller.token));
                return Said { event, refused };
            }
        };
        let name = self.sites[site].name;
        let foreign = |text: &str| NAMES.iter().any(|other| *other != name && text.contains(other));
        let event = match cmd {
            ApiCmd::Browse { path, .. } if foreign(path) => failed(cmd, "no such folder"),
            ApiCmd::Browse { path, generation } => {
                let asked = path.clone();
                let path = if path == crate::api::BEST_START { "music" } else { path };
                let dirs = [format!("{name}-1"), format!("{name}-2")];
                let listing = Box::new(listing(path, &[&dirs[0], &dirs[1]], &[&format!("{name}.mp3")]));
                Event::Listing { asked, listing, generation: *generation }
            }
            ApiCmd::Library { node, dest, generation } => {
                let album = |title: String| Album { name: Some(title), ..Default::default() };
                let data = match node {
                    LibraryNode::Album { name: title, .. } if foreign(title) => {
                        return Said { event: failed(cmd, "no such album"), refused: None };
                    }
                    LibraryNode::Album { name: title, .. } => {
                        // No song names a credit: the App asks for it.
                        LibraryData::Tracks(vec![track_by(&format!("music/{title} song.mp3"), name)])
                    }
                    LibraryNode::Artist(artist) => LibraryData::Albums(vec![album(format!("{artist} lp"))]),
                    _ => LibraryData::Albums(vec![album(format!("{name} one")), album(format!("{name} two"))]),
                };
                Event::Library { node: node.clone(), dest: *dest, data, generation: *generation }
            }
            ApiCmd::Search { query, generation, .. } => {
                let artists = vec![SearchGroup { name: format!("{name} {query}"), ..Default::default() }];
                let results = Box::new(SearchResults { artists, ..Default::default() });
                Event::SearchResults { query: query.clone(), results, generation: *generation }
            }
            ApiCmd::KeepGate { generation, .. } => {
                let listing = serde_json::json!({
                    "plugins": [{ "name": "federation-copy", "capabilities": ["acquire"], "scopes": ["folder"] }],
                    "jobs": { "allowed": true }
                });
                let plugins = Ok(serde_json::from_value(listing).expect("a listing"));
                Event::KeepGate { generation: *generation, plugins, destination: None }
            }
            ApiCmd::JobsLookup { seq, generation, recs, .. } => {
                let answer = Ok(vec![Default::default(); recs.len()]);
                Event::JobsLookup { seq: *seq, generation: *generation, answer }
            }
            ApiCmd::OwnPing { server, .. } => Event::OwnPing { server: server.clone(), ping: Some(self.ping(site)) },
            ApiCmd::AlbumCredit { seq, generation, artist } => {
                let row = |album: &str| crate::api::types::ArtistAlbumRow {
                    name: Some(format!("{name} {album}")),
                    album_artist: Some(artist.clone()),
                    credit_listed: true,
                    ..Default::default()
                };
                let rows = Some(vec![row("one"), row("two")]);
                Event::AlbumCredit { seq: *seq, generation: *generation, rows, refused: None }
            }
            ApiCmd::RenamePlaylist { from, .. } => {
                let taken = crate::api::ApiError::Server { status: 409, message: "that name is taken".into() };
                named(playlist_verb_event(PlaylistVerb::Rename(from), Err(taken)).expect("no 401"), cmd.clone())
            }
            _ => failed(cmd, "nothing of the kind"),
        };
        Said { event, refused: None }
    }

    // ── The App, as a shell runs it ─────────────────────────────────────────

    /// What the App asks goes out. `anew` for a press, and for a session just
    /// up, which opens its first folder: nothing asked before counts.
    fn send(&mut self, effects: Vec<Effect>, anew: bool) {
        self.app.note_pending(&effects);
        for effect in effects {
            let cmd = match effect {
                Effect::Api(cmd) => cmd,
                Effect::SaveSession => {
                    // A peer's session is its parent's sign-in (`save_login`).
                    let session = &self.app.session;
                    let id = session.peer.as_ref().map_or(&session.server_id, |(parent, _)| parent).clone();
                    let token = session.token.clone();
                    if token.as_ref().is_some_and(|token| token.starts_with("guest-")) {
                        self.fail("a guest's token was saved for a sign-in", format!("{token:?}"));
                    }
                    if let Some(known) = self.app.servers.iter_mut().find(|s| s.id == id) {
                        known.token = token;
                    }
                    continue;
                }
                _ => continue,
            };
            self.tell(|| format!("    asks {cmd:?}"));
            if let Some(room) = room_asking(&cmd) {
                if anew {
                    self.asks[room] = 0;
                } else {
                    self.asks[room] += 1;
                    if self.asked_with[room].as_ref() == Some(&self.app.session.token) {
                        self.fail("a room was asked again with the token it was asked with", format!("{cmd:?}"));
                    }
                    if self.asks[room] > u32::from(RENEWALS_IN_A_ROW) {
                        self.fail("a room was asked past the bound", format!("{cmd:?}"));
                    }
                }
                self.asked_with[room] = Some(self.app.session.token.clone());
                self.newest[room] = Some(cmd.clone());
                self.pressed |= anew && room == 0;
            }
            match &cmd {
                ApiCmd::JobsLookup { .. } => self.lookups += 1,
                ApiCmd::DirectAccess { .. } => self.renewals += 1,
                ApiCmd::Retarget { .. } => self.moves += 1,
                ApiCmd::Login { server, .. } => {
                    let at = self.owner(server);
                    let own = self.site(&self.app.session.server_id).map(|site| self.own(site));
                    if at.is_none() || at != own {
                        self.fail("a password went to a server that is not the session's own", server);
                    }
                }
                _ => {}
            }
            self.take(cmd);
        }
    }

    /// The window's shell sees each answer before the App has it, and opens
    /// its form by what the App says of it (`gui::servers::observe`).
    fn observe(&mut self, event: &Event) {
        let sent = self.form.as_ref().is_some_and(|form| form.submitting);
        let opened = match event {
            Event::Connected { .. } => None,
            Event::NeedsLogin { token, .. } if self.app.guest_turned_away(token) => return,
            Event::NeedsLogin { id, token, .. } if sent || self.app.wants_sign_in(id, token) => Some(self.app.keep_session_owner()),
            Event::Unauthorized { token } if self.app.signed_out_by(token) => Some(self.app.keep_session_owner()),
            Event::ConnectFailed { id, .. } => {
                if crate::config::account_of(id) == self.app.keep_session_owner() {
                    self.form.iter_mut().for_each(|form| form.submitting = false);
                }
                return;
            }
            _ => return,
        };
        self.form = opened.map(|account| Form { account, submitting: false });
    }

    fn land(&mut self) {
        let Some(Said { event, refused }) = self.out.pop_front() else { return };
        if let Event::TunnelClosed { id } = &event
            && self.app.pending_tunnel.as_ref() == Some(id)
            && !self.strict
        {
            return;
        }
        self.tell(|| format!("  lands {event:?}"));
        // The App hears nothing of what is said to the window's form, but that
        // the server of the code in it is up; nor of a server that was left
        // before it answered.
        let (event, of_a_code) = match event {
            Event::Dialled { dial, answer } => (*answer, Some(dial)),
            event => (event, None),
        };
        let wanted = self.pasted && of_a_code.is_none_or(|dial| dial == self.pastes);
        let kept = match (&event, of_a_code) {
            (Event::Connected { id, .. }, None) => !self.app.is_picked(id),
            (Event::Connected { .. }, Some(_)) => !wanted,
            (_, of_a_code) => of_a_code.is_some(),
        };
        let anew = matches!(event, Event::Connected { .. }) && !kept;
        let moved = matches!(&event, Event::Retargeted { identity, .. }
            if self.app.connected && self.app.moves_void == 0 && *identity == self.app.session.server_id);
        let answers = match &event {
            Event::Listing { generation, .. } | Event::Library { generation, .. } | Event::SearchResults { generation, .. } => {
                *generation == self.app.session_gen()
            }
            _ => false,
        };
        if anew || answers {
            self.asks = [0; 3];
        }
        let shows = self.folder_that_comes(&event);
        let failing = failing(&event).map(|(ask, why)| (ask, why, self.standing()));
        let was = (self.app.connected, self.app.session.token.clone(), self.app.session.server_id.clone());
        let doubted: Vec<Option<String>> =
            self.sites.iter().map(|s| self.app.direct.get(&s.id).and_then(|d| d.refused.clone())).collect();
        let dialled = matches!(event, Event::TunnelFailed { .. } | Event::TunnelStatus { .. }) && !self.strict;
        let connect = if wanted { self.of_the_paste(&event, of_a_code.is_some()) } else { None };
        let effects = if kept {
            Vec::new()
        } else {
            self.observe(&event);
            self.app.apply_event(event)
        };
        if let Some((ask, why, before)) = failing {
            self.only_its_own(ask.as_ref(), why, before);
        }
        if let Some(folder) = shows
            && (self.app.path != folder || self.app.files.entries.is_empty())
        {
            let what = format!("{folder:?}, and Files is at {:?}", self.app.path);
            self.fail("the folder pressed last came, and is not on screen", what);
        }
        self.pressed &= !anew;
        if let Some(cmd) = connect {
            self.tell(|| format!("    the window asks {cmd:?}"));
            self.take(cmd);
        }
        self.stamp();
        if moved && self.app.album_credit_waits() {
            self.fail("an album's credit waits on", "the session has moved");
        }
        if self.app.session.server_id != was.2 {
            self.leave();
        }
        if let Some((at, token)) = refused {
            let own = self.site(&was.2).map(|site| self.own(site));
            let signed_out = was.0 && !self.app.connected;
            let its_own = Some(at) == own && token == was.1;
            if signed_out && !its_own {
                self.fail("signed out by another's 401", format!("{}'s, to {token:?}", self.sites[at].name));
            }
            if was.0 && its_own && !signed_out {
                self.fail("the session's own 401 went unheard", self.sites[at].name);
            }
            if signed_out && self.form.is_none() {
                self.fail("signed out, and no form to sign in with", self.sites[at].name);
            }
        }
        for (at, before) in doubted.into_iter().enumerate() {
            let site = &self.sites[at];
            if let Some(state) = self.app.direct.get(&site.id)
                && !dialled
                && state.refused != before
                && let Some(ticket) = &state.refused
                && !site.refused.contains(&ticket.replace("mstrfedg1:", "guest-"))
            {
                self.fail("a good ticket was refused", ticket.clone());
            }
        }
        self.send(effects, anew);
        self.frame();
    }

    /// The folder that `event` brings, where that is the one pressed last: it
    /// is to be on screen once the App has it. A failure of its own, and a 401
    /// that may be its, let it go.
    fn folder_that_comes(&mut self, event: &Event) -> Option<String> {
        let asked = self.newest[0].as_ref().filter(|_| self.pressed)?;
        let folder = match event {
            Event::Listing { listing, generation, .. } => {
                let path = listing.path.trim_matches('/').to_string();
                (*asked == ApiCmd::Browse { path: path.clone(), generation: *generation }).then_some(path)
            }
            _ => None,
        };
        let lost = match event {
            Event::Failed { ask, .. } => **ask == *asked,
            Event::Unauthorized { .. } => true,
            _ => false,
        };
        self.pressed = folder.is_none() && !lost;
        folder
    }

    fn standing(&self) -> Standing {
        let app = &self.app;
        let rows = |entries: &[Entry]| entries.iter().map(|entry| entry.label().to_string()).collect::<Vec<_>>();
        let room = |behind: &[Trail], up: &[Entry], cursor: Option<usize>| -> Room {
            (behind.iter().map(|step| rows(&step.entries)).chain([rows(up)]).collect(), cursor)
        };
        let files = &app.files;
        // The rows kept with the way back, or the last column's; or, with
        // neither, those that are up.
        let folder_left = app.browse_undo.as_ref().map(|(path, held)| {
            let left = match (held, files.trail.split_last()) {
                (Some(step), _) => room(&files.trail, &step.entries, Some(step.chosen)),
                (None, Some((step, behind))) => room(behind, &step.entries, Some(step.chosen)),
                (None, None) => room(&[], &files.entries, files.state.selected()),
            };
            (path.clone(), left)
        });
        let mooded = app.mood_undo.as_ref().filter(|(_, asked)| asked == app.library_node());
        Standing {
            waits: self.waits(),
            rooms: ASKING_ROOMS.map(|tab| {
                let pane = app.pane_for(tab);
                room(&pane.trail, &pane.entries, pane.state.selected())
            }),
            path: app.path.clone(),
            library: (app.library_node().clone(), app.library_stack.parent().cloned()),
            search: (app.search_node().clone(), app.search_stack.parent().cloned()),
            said: app.message.as_ref().map(|message| (message.kind, message.text.clone())),
            folder_left,
            list_left: mooded.map(|(answered, _)| answered.clone()),
        }
    }

    /// `ask` has failed, or something that is no ask, and all was as `before`.
    /// It has ended the wait for it, with the way in undone that led there,
    /// and has said why; or it was an ask that nobody waited for any more, and
    /// nothing has come of it. Nothing else is another than it was.
    fn only_its_own(&mut self, ask: Option<&ApiCmd>, why: String, before: Standing) {
        let after = self.standing();
        let room = ask.and_then(room_asking);
        let awaited = room.filter(|&room| before.waits[room].1 && self.newest[room].as_ref() == ask);
        let mut due = before;
        if room.is_none() || awaited.is_some() {
            due.said = Some((MessageKind::Error, why));
        }
        if let Some(room) = awaited {
            due.waits[room].1 = false;
        }
        if awaited == Some(0)
            && let Some(left) = due.folder_left.take()
        {
            (due.path, due.rooms[0]) = left;
        }
        if awaited == Some(1)
            && let Some(answered) = due.list_left.take()
        {
            due.library.0 = answered;
        }
        if due != after {
            self.fail("a failure did more or less than end its own wait", format!("{ask:?}, {due:?} against {after:?}"));
        }
    }

    /// A frame of Files, drawn after whatever may have changed it: what it
    /// asks of the page's marks, as `keep_doors::ask` has it.
    fn frame(&mut self) {
        use crate::tui::app::keep::{MarkAsk, MarksPage};
        let app = &mut self.app;
        let path = app.path.clone();
        let rows: Vec<String> = app
            .files
            .entries
            .iter()
            .filter_map(|entry| if let Entry::Dir { path, .. } = entry { Some(path.clone()) } else { None })
            .collect();
        let asks: Vec<MarkAsk> = std::iter::once(&path).chain(&rows).map(|row| MarkAsk::Folder(row)).collect();
        let effects = app.keep_marks_ask(&MarksPage::Files(path.clone()), &asks);
        self.send(effects, false);
    }

    /// Some answers read the clock themselves, which stands still here.
    fn stamp(&mut self) {
        let (began, now) = (self.began, self.now);
        let real = |at: &mut Instant| {
            if *at < began {
                *at = now;
            }
        };
        for state in self.app.direct.values_mut() {
            state.last_failure.iter_mut().for_each(real);
            state.fetched_at.iter_mut().for_each(real);
        }
        self.app.tunnel_retry.values_mut().chain(&mut self.app.move_retry).for_each(|retry| real(&mut retry.failed_at));
        self.app.album_credit_since().into_iter().for_each(real);
    }

    fn wait(&mut self, millis: u64) {
        self.now += std::time::Duration::from_millis(millis);
        let effects = self.app.tick_at(self.now);
        if self.app.album_credit_waits() && !self.app.renewal_coming() {
            self.fail("an album's credit waits on", "nothing is to renew the session's access");
        }
        self.send(effects, false);
        self.frame();
    }

    fn switch(&mut self, to: usize) {
        if self.app.connected && self.app.session.server_id == self.sites[to].id {
            return;
        }
        self.keep_place();
        self.picked = to;
        self.form = None;
        self.leave();
        let own = self.own(to);
        let known = self.app.servers[own].clone();
        let tunnelled = crate::quickconnect::is_tunnel_id(&known.id);
        let session = Session {
            server: if tunnelled { String::new() } else { known.id.clone() },
            server_id: self.sites[to].id.clone(),
            tunnel_code: known.pairing.clone(),
            token: known.token.clone(),
            username: Some("paul".into()),
            self_signed: false,
            peer: self.sites[to].parent.map(|(_, row)| (known.id.clone(), row)),
        };
        let effects = self.app.adopt_server(session, self.places.get(&to).cloned());
        self.send(effects, true);
    }

    fn keep_place(&mut self) {
        if self.app.connected
            && let Some(left) = self.site(&self.app.session.server_id)
        {
            self.places.insert(left, self.app.path.clone());
        }
    }

    /// A pairing code pasted in the window, of a server that asks for no
    /// sign-in: dialled while the session goes on as it was.
    fn paste(&mut self) {
        self.pasted = true;
        self.pastes += 1;
        self.sites[PAIRED].takes.insert(String::new());
        let id = self.sites[PAIRED].id.clone();
        self.app.tunnel_hold = Some(id.clone());
        self.take(ApiCmd::TunnelOpen { id, credential: crate::quickconnect::testing::sample_code().into() });
    }

    /// What the window makes of `event` before the App hears it, as
    /// `gui::servers::observe` has it: once the tunnel of the code is up, it
    /// connects through it, which it returns; and the App is made ready for
    /// the server that answers, where `to_the_code` is what it asked itself.
    fn of_the_paste(&mut self, event: &Event, to_the_code: bool) -> Option<ApiCmd> {
        let paired = self.sites[PAIRED].id.clone();
        match event {
            Event::TunnelUp { id, local_url, local_token } if *id == paired => {
                let ask = ApiCmd::Connect {
                    server: local_url.clone(),
                    identity: paired,
                    token: None,
                    self_signed: false,
                    peer: None,
                    local_token: Some(local_token.clone()),
                };
                return Some(ApiCmd::Dial { dial: self.pastes, ask: Box::new(ask) });
            }
            Event::Connected { .. } if to_the_code => {
                self.app.opens_at = if self.app.session.server_id == paired {
                    Some(self.app.path.clone())
                } else {
                    self.keep_place();
                    self.places.get(&PAIRED).cloned()
                };
                (self.app.connecting, self.app.signing_in) = (false, false);
                self.app.session.tunnel_code = Some(crate::quickconnect::testing::sample_code());
                self.app.shed_server_state();
                self.picked = PAIRED;
            }
            // It asks for a sign-in after all, and the form is put away.
            Event::NeedsLogin { .. } | Event::ConnectFailed { .. } if to_the_code => {}
            Event::TunnelFailed { id, .. } if *id == paired => {}
            _ => return None,
        }
        self.put_away();
        None
    }

    /// The window's form is done with, or called off: nobody waits for what is
    /// said to its code from here on.
    fn put_away(&mut self) {
        if std::mem::take(&mut self.pasted) {
            self.app.tunnel_hold = None;
        }
    }

    /// The session is another server's: nobody waits for what the last one was
    /// asked, though it is still to come.
    fn leave(&mut self) {
        self.newest = [None, None, None];
        self.pressed = false;
    }

    fn open(&mut self, tab: Tab, n: usize) {
        self.app.end_query_edit();
        self.app.tab = tab;
        self.app.focus = Focus::Browser;
        let rows: Vec<usize> = (0..self.app.pane().entries.len())
            .filter(|&row| !matches!(self.app.pane().entries[row], Entry::Parent | Entry::Track { .. }))
            .collect();
        if rows.is_empty() || !self.app.connected {
            return;
        }
        self.app.pane_mut().state.select(Some(rows[n % rows.len()]));
        let effects = self.app.handle_action(Action::Activate);
        self.send(effects, true);
    }

    /// False where nothing was sent: the tunnel to its server is down.
    fn sign_in(&mut self) -> bool {
        let Some(form) = self.form.as_mut().filter(|form| !form.submitting) else { return false };
        let Some(login) = signing_in(&self.app, &form.account) else { return false };
        form.submitting = true;
        self.app.signing_in = true;
        self.send(vec![Effect::Api(login)], true);
        true
    }

    fn step(&mut self, step: Step) {
        // The form has the keyboard and the pointer.
        if self.pasted && step.is_a_press() {
            return;
        }
        self.tell(|| format!("{step:?}"));
        match step {
            Step::Paste => self.paste(),
            Step::PutAway => self.put_away(),
            Step::Switch(to) => self.switch(to % self.sites.len()),
            Step::Folder(n) => self.open(Tab::Files, n),
            Step::Jump(n) => {
                self.app.end_query_edit();
                if self.app.connected
                    && let Some(at) = self.site(&self.app.session.server_id)
                {
                    let effects = self.app.jump_to_folder(format!("music/{}-{}", self.sites[at].name, 1 + n % 2));
                    self.send(effects, true);
                }
            }
            Step::Album => self.open(Tab::Library, 0),
            Step::Found => self.open(Tab::Search, 0),
            Step::Back => {
                self.app.end_query_edit();
                if self.app.connected {
                    self.pressed &= self.app.tab != Tab::Files;
                    let effects = self.app.handle_action(Action::Back);
                    self.send(effects, true);
                }
            }
            Step::Albums => {
                self.app.end_query_edit();
                if self.app.connected {
                    let effects = self.app.open_library_node(LibraryNode::Albums(MoodFilter::NONE), true);
                    self.send(effects, true);
                }
            }
            Step::Wall => {
                self.app.end_query_edit();
                if self.app.connected {
                    self.app.seat_albums_from_cache();
                }
            }
            Step::Moods(n) => {
                self.app.end_query_edit();
                if self.app.connected {
                    let moods = MOOD_TAGS.get(n % 4).map_or(MoodFilter::NONE, |tag| MoodFilter::NONE.toggle_tag(tag));
                    let effects = self.app.switch_moods(moods);
                    self.send(effects, true);
                }
            }
            Step::Search(n) => {
                if self.app.connected {
                    let effects = searched(&mut self.app, WORDS[n % WORDS.len()]);
                    self.send(effects, true);
                }
            }
            Step::Again => {
                // It lies under the form, which is closed first.
                self.form = None;
                let effects = self.app.reconnect();
                self.send(effects, true);
            }
            Step::SignIn => {
                self.sign_in();
            }
            Step::Queue => self.app.push_queue(track("music/queued.mp3")),
            Step::Unqueue => {
                // Its word about the queue would hide what was last said of
                // the server, which [`World::quiet`] asks after.
                let said = self.app.message.clone();
                let effects = self.app.clear_queue();
                self.app.message = said;
                self.send(effects, true);
            }
            Step::Copies => {
                let mut effects = self.app.keep_ask_gate();
                effects.extend(self.app.copies_try_again());
                self.send(effects, true);
            }
            Step::Rename => {
                // A connected server has no playlists of theirs.
                if self.app.connected && self.app.session.peer.is_none() {
                    let rename = ApiCmd::RenamePlaylist { from: "evening".into(), to: "morning".into() };
                    self.send(vec![Effect::Api(rename)], true);
                }
            }
            Step::Land => self.land(),
            Step::Change => self.change(),
            Step::Dial(n, reuse) => self.dial(n, reuse),
            Step::Serve(n) if !self.reads.is_empty() => {
                let n = n % self.reads.len();
                if self.reads[n].said.is_none() {
                    let (caller, cmd) = (self.reads[n].caller.clone(), self.reads[n].cmd.clone());
                    self.reads[n].said = Some(self.answer(caller.as_ref(), &cmd));
                }
            }
            Step::Answer(n) if !self.reads.is_empty() => {
                let Asked { caller, cmd, said } = self.reads.remove(n % self.reads.len());
                let said = said.unwrap_or_else(|| self.answer(caller.as_ref(), &cmd));
                self.out.push_back(said);
            }
            Step::Fails(n) if !self.reads.is_empty() => {
                let Asked { cmd, .. } = self.reads.remove(n % self.reads.len());
                self.say(failed(&cmd, "it was lost on the way"));
            }
            Step::Serve(_) | Step::Answer(_) | Step::Fails(_) => {}
            Step::Seek => self.say(Event::Error("this song cannot be sought in".into())),
            Step::Up(n, up) => self.up(n % self.sites.len(), up),
            Step::SignedOut(n) => {
                let own = self.own(n % self.sites.len());
                if self.strict || !self.sites[own].takes.contains("") {
                    self.sites[own].takes.clear();
                }
            }
            Step::Refuses(n) => {
                if self.sites[n % self.sites.len()].parent.is_some() {
                    let n = n % self.sites.len();
                    self.sites[n].takes.clear();
                }
            }
            Step::Closed(n, closed) => {
                let n = n % self.sites.len();
                self.sites[n].closed = closed;
            }
            Step::Granting(n, grants) => {
                let n = n % self.sites.len();
                self.sites[n].grants = grants;
            }
            Step::Brief(n) => {
                let n = n % self.sites.len();
                self.sites[n].brief = true;
            }
            Step::Wait(millis) => self.wait(millis),
            Step::Settle => {
                for _ in 0..3 {
                    self.drain();
                    self.wait(1_000);
                }
                self.drain();
            }
        }
        self.look();
    }

    fn up(&mut self, at: usize, up: bool) {
        self.sites[at].up = up;
        let id = self.sites[at].id.clone();
        // One that was refused dials no more before it has another ticket.
        let refused = crate::quickconnect::TunnelStatus::Rejected;
        if self.slots.get(&id).and_then(|slot| slot.tunnel.as_ref()).is_none_or(|tunnel| tunnel.status != refused) {
            self.redial(&id);
        }
    }

    // ── What must hold ──────────────────────────────────────────────────────

    /// After every step.
    fn look(&mut self) {
        let session = &self.app.session;
        if session.server_id.is_empty() {
            return;
        }
        let named = crate::config::peer_identity_parts(&session.server_id).map(|(row, parent)| (parent.to_string(), row));
        if named != session.peer {
            let what = format!("{} against {:?}", session.server_id, session.peer);
            return self.fail("the session's peer and its name differ", what);
        }
        let Some(me) = self.site(&session.server_id) else {
            let what = session.server_id.clone();
            return self.fail("the session is no server's", what);
        };
        let own = self.own(me);
        if session.tunnel_code.is_some() && session.tunnel_code != self.app.servers[own].pairing {
            return self.fail("another server's pairing code", self.sites[me].name);
        }
        if let Some(form) = &self.form {
            let at = self.owner(&form.account);
            if at.is_none_or(|at| self.sites[at].parent.is_some()) || (!self.app.connected && at != Some(own)) {
                let what = format!("{} for {}", form.account, self.sites[me].name);
                return self.fail("a sign-in form at the wrong server", what);
            }
        }
        if self.app.connected {
            let guest = session.token.as_deref().is_some_and(|token| token.starts_with("guest-"));
            let at = self.owner(&session.server);
            // The port of a peer's tunnel let go may be another's by now. The
            // session is moved off it, and what goes there meanwhile gets no
            // further than that one's bridge.
            let let_go = guest && !self.app.session_is_direct();
            if !let_go && at != Some(if guest { me } else { own }) {
                let what = format!("{} with {:?} at {}", self.sites[me].name, session.token, session.server);
                return self.fail("the session's address and its token differ", what);
            }
            // What a song or a cover of the session's is asked for with.
            if let Ok(reach) = self.app.reach(&self.app.origin()) {
                let caller = Caller { base: reach.base, token: reach.token, peer: reach.peer, local: reach.local_token };
                if let Some(wrong) = self.astray(&caller) {
                    return self.fail(wrong, format!("{caller:?}"));
                }
            }
        }
        // Rows and places: called by the site they came from.
        let name = self.sites[me].name;
        let foreign = |text: &str| NAMES.iter().any(|other| *other != name && text.contains(other));
        let app = &self.app;
        let shown = [&app.files, &app.library, &app.search]
            .into_iter()
            .flat_map(|pane| pane.entries.iter().chain(pane.trail.iter().flat_map(|step| step.entries.iter())))
            .map(Entry::label)
            .chain([app.path.as_str()])
            .find(|text| foreign(text));
        if let Some(text) = shown {
            let what = format!("{text:?} under {name}");
            return self.fail("another server's rows", what);
        }
        let inside = |entry: &Entry| match entry {
            Entry::Dir { path, .. } => path.rsplit_once('/').map(|(head, _)| head.to_string()),
            Entry::Track { track, .. } => track.filepath.rsplit_once('/').map(|(head, _)| head.to_string()),
            _ => None,
        };
        // Back past what is remembered has the path ahead of the rows, until
        // the folder it asked for comes or does not.
        if !app.opening
            && !app.files.loading
            && let Some(folder) = app.files.entries.iter().filter_map(inside).find(|folder| *folder != app.path)
        {
            let what = format!("{folder:?} at {:?}", app.path);
            return self.fail("another folder's rows", what);
        }
        let stray = |pane: &Pane, node: &LibraryNode| {
            let (LibraryNode::Album { name: of, .. } | LibraryNode::Artist(of)) = node else { return None };
            let row = pane.entries.iter().find(|e| !matches!(e, Entry::Parent) && !e.label().contains(of.as_str()))?;
            Some(format!("{:?} in {of:?}", row.label()))
        };
        let found = match app.search_node() {
            SearchNode::Library(node) => stray(&app.search, node),
            _ => None,
        };
        if let Some(what) = stray(&app.library, app.library_node()).or(found) {
            self.fail("another album's rows", what);
        }
    }

    /// Everything out answered and taken, whatever it leads to.
    fn drain(&mut self) {
        for _ in 0..500 {
            let step = if !self.out.is_empty() {
                Step::Land
            } else if !self.reads.is_empty() {
                Step::Answer(0)
            } else if self.changing.is_some() {
                Step::Change
            } else if !self.dials.is_empty() || !self.codes.is_empty() {
                Step::Dial(0, false)
            } else {
                return;
            };
            self.step(step);
            if self.fault.is_some() {
                return;
            }
        }
        self.fail("it never goes quiet", "five hundred steps on");
    }

    /// All that is waited for in this walk, and whether it is: the three rooms
    /// first, by [`ASKING_ROOMS`]' order. Nobody asks here for a path, for what
    /// Discover and Peer recs show, or for Auto DJ's preview.
    fn waits(&self) -> [(&'static str, bool); 11] {
        let app = &self.app;
        [
            ("the folder", app.files.loading),
            ("the list", app.library.loading),
            ("the search", app.search.loading || app.search_phase() == SearchPhase::Out),
            ("the gate", app.keep.gate.asking),
            ("the copies", app.keep.book.asking.is_some()),
            ("the marks", app.keep_marks_out()),
            ("the connect", app.connecting),
            ("the sign-in", app.signing_in),
            ("the pasted code", self.pasted),
            ("the move", app.moves_out > 0),
            ("the ticket", app.direct.values().any(|state| state.asking)),
        ]
    }

    /// Nobody presses anything and nothing changes out there, for four
    /// minutes: every wait ends, and nobody is asked without end.
    fn quiet(&mut self) {
        (self.renewals, self.moves, self.lookups) = (0, 0, 0);
        self.tell(|| "quiet".into());
        for wait in std::iter::repeat_n(1_000, 15).chain(std::iter::repeat_n(12_000, 20)) {
            self.drain();
            if self.fault.is_some() {
                return;
            }
            self.wait(wait);
        }
        self.drain();
        self.look();
        // Two peers at most are the session's and the queue's; each refused
        // ticket has its minute. A page's marks are looked up once.
        if self.renewals > 12 || self.moves > 12 || self.lookups > 12 {
            let (renewals, moves, lookups) = (self.renewals, self.moves, self.lookups);
            self.fail("asked without end", format!("{renewals} asks of the parents, {moves} moves, {lookups} lookups"));
        }
        let app = &self.app;
        let mut waits = self.waits();
        // The first folder of a server that asks for a sign-in comes after it.
        waits[0].1 &= app.connected || self.form.is_none();
        let still = waits.into_iter().find(|(_, waits)| *waits).map(|(what, _)| what);
        let loading = app
            .message
            .as_ref()
            .is_some_and(|message| message.kind == MessageKind::Info && message.text.starts_with("loading "));
        let told = app.connected
            || app.session.server_id.is_empty()
            || self.form.is_some()
            || app.message.as_ref().is_some_and(|message| message.kind == MessageKind::Error);
        let message = format!("{:?}", app.message);
        if let Some(what) = still {
            self.fail("a wait without end", format!("{what}, {message}"));
        } else if loading {
            self.fail("a list is said to be loading that nobody waits for", message);
        } else if !told {
            self.fail("not connected, and nobody told", message);
        } else if self.passed_by() {
            self.fail("its own tunnel is up, and it goes by its parent", message);
        } else if app.connected && self.whose.as_ref() != Some(&app.session.server_id) {
            let what = format!("{:?} for {}", self.whose, app.session.server_id);
            self.fail("the session is read from another server", what);
        } else if app.connected && self.client.as_ref().is_none_or(|client| client.base != app.session.server) {
            let what = format!("{:?} for {}", self.client, app.session.server);
            self.fail("the session is read elsewhere than it says", what);
        }
    }

    /// Whether the session goes by its peer's parent though the peer's own
    /// tunnel is connected and nothing is known against the ticket. Not where
    /// its move failed and waits for its turn: after ten of them that is five
    /// minutes, longer than the quiet is.
    fn passed_by(&self) -> bool {
        let app = &self.app;
        let Some((parent, _)) = &app.session.peer else { return false };
        let id = &app.session.server_id;
        let connected = crate::quickconnect::TunnelStatus::Connected;
        let up = matches!(app.tunnels.get(id), Some(TunnelState::Up { status, .. }) if *status == connected);
        let ends = app.direct_ticket(id).and_then(|ticket| ticket.expires_at);
        let in_date = ends.is_none_or(|ends| std::time::SystemTime::now() < ends);
        app.connected && !app.session_is_direct() && !self.move_waits() && up && app.direct_ready(id, parent) && in_date
    }

    /// Whether a move of the session's failed, and is not to be made again yet.
    fn move_waits(&self) -> bool {
        self.app.move_retry.as_ref().is_some_and(|retry| {
            self.now.saturating_duration_since(retry.failed_at) < tunnel_retry_delay(retry.failures)
        })
    }

    /// Whether no press helps the session until its server is left and picked
    /// again: by the older fault of this module's list, or, where its tunnel
    /// is let go, for as long as its move waits.
    fn stranded(&self) -> bool {
        let Some((parent, _)) = self.app.session.peer.as_ref().filter(|_| !self.strict) else { return false };
        let on_a_bridge = self.app.connected && self.app.session_on_peer_bridge();
        let saved = self.app.servers.iter().find(|known| known.id == *parent).and_then(|known| known.token.as_ref());
        let parent_refuses = saved.is_some_and(|token| self.site(parent).is_some_and(|at| !self.sites[at].takes.contains(token)));
        on_a_bridge && (parent_refuses || !self.app.session_is_direct() && self.move_waits())
    }

    /// All is well out there again, and the user tries: at most a few presses
    /// on, the server picked shows a folder of its own.
    fn mend(&mut self) {
        self.tell(|| "mended".into());
        for at in 0..self.sites.len() {
            self.sites[at].closed = false;
            self.sites[at].grants = Grants::Anew;
            if let Some((ticket, _)) = &self.sites[at].minted
                && self.sites[at].parent.is_some()
            {
                let guest = ticket.guest_token.clone();
                self.sites[at].takes.insert(guest);
            }
            self.up(at, true);
        }
        self.quiet();
        let mut in_vain = false;
        for _ in 0..8 {
            if self.fault.is_some() {
                return;
            }
            self.tell(|| "tries".into());
            if self.app.session.server_id != self.sites[self.picked].id {
                self.switch(self.picked);
            } else if self.app.connected && self.app.files.entries.is_empty() || in_vain && self.stranded() {
                in_vain = false;
                // Its first folder failed: nothing there to press.
                let back = self.picked;
                self.step(Step::Switch(usize::from(back == 0)));
                self.step(Step::Switch(back));
            } else if self.app.connected {
                // What still stands from before is no answer to this press.
                self.app.message = None;
                self.open(Tab::Files, 0);
                self.step(Step::Settle);
                let said = self.app.message.as_ref().map(|message| message.kind);
                if self.app.connected && said != Some(MessageKind::Error) && self.app.files.entries.len() > 1 {
                    return;
                }
                in_vain = true;
                continue;
            } else if self.sign_in() {
                self.step(Step::Settle);
                in_vain = !self.app.connected;
                continue;
            } else {
                self.step(Step::Again);
            }
            self.step(Step::Settle);
        }
        self.fail("it never works again", format!("{:?} {:?}", self.app.session, self.app.message));
    }
}

impl Caller {
    fn of(reach: &Reach) -> Caller {
        Caller {
            base: reach.base.clone(),
            token: reach.token.clone(),
            peer: reach.peer,
            local: reach.local_token.clone(),
        }
    }
}

/// Whom a Connect or a sign-in is for (`worker::browsed_as`).
fn browsed_as(identity: String, peer: Option<i64>) -> String {
    match peer {
        Some(row) if crate::config::peer_identity_parts(&identity).is_none() => crate::config::peer_identity(&identity, row),
        _ => identity,
    }
}

fn connect_failed(identity: String, peer: Option<i64>) -> Event {
    Event::ConnectFailed { id: browsed_as(identity, peer), why: "could not reach server".into() }
}

/// What `cmd` comes to where it fails: by its own answer, where that can say
/// so, else under the name that the worker gives it.
fn failed(cmd: &ApiCmd, why: &str) -> Event {
    let unreachable = || crate::api::PluginFailure::Unreachable(why.into());
    match cmd {
        ApiCmd::FederationPeers { parent } => Event::FederationPeers { parent: parent.clone(), peers: None },
        ApiCmd::DirectAccess { parent, id, .. } => {
            Event::DirectAccess { parent: parent.clone(), id: *id, answer: DirectAnswer::Failed(why.into()) }
        }
        ApiCmd::KeepGate { generation, .. } => {
            Event::KeepGate { generation: *generation, plugins: Err(unreachable()), destination: None }
        }
        ApiCmd::Jobs { seq, generation, .. } => {
            Event::Jobs { seq: *seq, generation: *generation, answer: Err(unreachable()) }
        }
        ApiCmd::JobsLookup { seq, generation, .. } => {
            Event::JobsLookup { seq: *seq, generation: *generation, answer: Err(unreachable()) }
        }
        ApiCmd::OwnPing { server, .. } => Event::OwnPing { server: server.clone(), ping: None },
        ApiCmd::AlbumCredit { seq, generation, .. } => {
            Event::AlbumCredit { seq: *seq, generation: *generation, rows: None, refused: None }
        }
        _ => match unasked(cmd.clone()) {
            Event::Error(_) => named(Event::Error(why.into()), cmd.clone()),
            itself => itself,
        },
    }
}

/// What has failed where `event` says that something has: the ask, but for
/// what is none, and why.
fn failing(event: &Event) -> Option<(Option<ApiCmd>, String)> {
    match event {
        Event::Error(why) => Some((None, why.clone())),
        Event::Failed { ask, why } => Some((Some((**ask).clone()), why.clone())),
        Event::SearchFailed { query, seq, generation, why } => {
            Some((Some(ApiCmd::Search { query: query.clone(), seq: *seq, generation: *generation }), why.clone()))
        }
        _ => None,
    }
}

/// Which of the rooms `cmd` is an ask of, by [`ASKING_ROOMS`]' order.
fn room_asking(cmd: &ApiCmd) -> Option<usize> {
    match cmd {
        ApiCmd::Browse { .. } => Some(0),
        ApiCmd::Library { dest: Tab::Library, .. } => Some(1),
        ApiCmd::Library { .. } | ApiCmd::Search { .. } => Some(2),
        _ => None,
    }
}

/// One run: what went wrong in it, if anything, and all that was said, where
/// that is wanted.
fn walk(steps: &[Step], told: bool) -> Result<(), (String, Vec<String>)> {
    let mut world = World::new();
    world.log = told.then(Vec::new);
    for step in steps {
        world.step(*step);
        if world.fault.is_some() {
            break;
        }
    }
    if world.fault.is_none() {
        world.quiet();
    }
    if world.fault.is_none() {
        world.mend();
    }
    match world.fault {
        Some(fault) => Err((fault, world.log.unwrap_or_default())),
        None => Ok(()),
    }
}

/// The steps a seed deals: a splitmix, so the same on every machine.
fn deal(seed: u64) -> Vec<Step> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut next = move |below: u64| {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % below
    };
    // Mostly about a peer and its parent, or nothing would ever come of it.
    let home = [2, 3, 5][next(3) as usize];
    let mut steps = vec![Step::Switch(if home == 5 { 4 } else { 1 })];
    // And mostly from where a peer is read over its own tunnel: by chance
    // alone few runs come that far.
    if next(4) > 0 {
        steps.extend([Step::Settle, Step::Switch(home)]);
        if next(4) > 0 {
            steps.push(Step::Settle);
        }
    }
    for _ in 0..20 + next(60) {
        let any = next(6) as usize;
        let near = if next(3) == 0 { any } else { home };
        let flip = next(2) == 0;
        steps.push(match next(112) {
            0..28 => Step::Land,
            28 => Step::PutAway,
            29 => Step::Paste,
            30..44 => Step::Answer(any),
            44..49 => Step::Serve(any),
            49..57 => Step::Change,
            57..62 => Step::Dial(any, next(8) == 0),
            62..70 => Step::Wait([100, 100, 1_000, 6_000, 12_000, 61_000][any]),
            70..75 => Step::Switch(near),
            75..81 => Step::Folder(any),
            81 => Step::Settle,
            82 => Step::Back,
            83 => Step::Albums,
            84 => Step::Album,
            85..87 => Step::Search(any),
            87 => Step::Found,
            88 => Step::Again,
            89 => Step::SignIn,
            90 => [Step::Queue, Step::Unqueue][usize::from(flip)],
            91 => Step::Copies,
            92 => Step::Up(near, flip),
            93 => Step::SignedOut(near),
            94..97 => Step::Refuses(near),
            97 => Step::Closed(near, flip),
            98 => Step::Granting(near, [Grants::Anew, Grants::Same, Grants::Denied, Grants::Failed][any % 4]),
            99 => Step::Brief(near),
            100..104 => Step::Fails(any),
            104 => Step::Seek,
            105 => Step::Rename,
            106..109 => Step::Moods(any),
            109..111 => Step::Jump(any),
            _ => Step::Wall,
        });
    }
    steps
}

/// The kind of fault, which cutting a run down must not change.
fn kind(fault: &str) -> &str {
    fault.split(':').next().unwrap_or(fault)
}

/// `steps` without every stretch the fault does not need.
fn cut_down(mut steps: Vec<Step>, fault: &str) -> Vec<Step> {
    let mut stretch = steps.len() / 2;
    while stretch > 0 {
        let mut at = 0;
        while at < steps.len() {
            let mut fewer = steps.clone();
            fewer.drain(at..(at + stretch).min(steps.len()));
            match walk(&fewer, false) {
                Err((other, _)) if kind(&other) == kind(fault) => steps = fewer,
                _ => at += stretch,
            }
        }
        stretch /= 2;
    }
    steps
}

#[test]
fn a_connected_servers_session_holds_through_whatever_order_things_come_in() {
    let _en = english();
    let number = |name: &str| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let seeds = match number("MSTREAM_WALK_SEED") {
        Some(seed) => seed..seed + 1,
        None => 0..number("MSTREAM_WALKS").unwrap_or(1_000),
    };
    let all = std::env::var("MSTREAM_WALK_ALL").is_ok();
    let mut kinds: BTreeMap<String, (u32, usize, String)> = BTreeMap::new();
    for seed in seeds {
        let steps = deal(seed);
        let Err((fault, _)) = walk(&steps, false) else { continue };
        let steps = if all && kinds.contains_key(kind(&fault)) { steps } else { cut_down(steps, &fault) };
        let (fault, log) = walk(&steps, true).expect_err("cut down, it fails the same");
        let story = format!("seed {seed}: {fault}\n{steps:?}\n{}", log.join("\n"));
        assert!(all, "{story}");
        let seen = kinds.entry(kind(&fault).to_string()).or_insert((0, usize::MAX, String::new()));
        seen.0 += 1;
        if steps.len() < seen.1 {
            (seen.1, seen.2) = (steps.len(), story);
        }
    }
    let told: Vec<String> = kinds.iter().map(|(kind, (n, _, story))| format!("== {n} of {kind}\n{story}\n")).collect();
    assert!(told.is_empty(), "{}", told.join("\n"));
}
