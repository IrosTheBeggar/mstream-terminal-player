//! Servers: the header dropdown, the add/edit form, the Manage Servers
//! room and the pairing QR — everything the GUI knows about the saved
//! server list.
//!
//! Two roads touch the network here, deliberately different. Adding or
//! editing an entry runs a ONE-SHOT client on its own thread: the live
//! session — and the api worker's client — are never touched until the
//! new server has actually answered, so a typo'd address is refused
//! without costing the music. SWITCHING is the opposite: it must repoint
//! the session, so it goes through the App's own funnel
//! ([`App::adopt_server`] → `begin()` → the api worker installs the new
//! client), which is also what keeps tunnel identities, token storage and
//! the Connected follow-ups working unchanged.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use rust_i18n::t;

use crate::api::{ApiError, Client};
use crate::config::{self, Config};
use crate::input::typed_letter;
use crate::kit::{dim, modal_frame_on, modal_close, tall_button, tall_frame, tall_secondary};
use crate::kit::theme::{legacy_conhost, th};
use crate::tui::worker::{ApiCmd, Event};
use crate::tui::app::Effect;

use super::playlists::DOUBLE_CLICK;
use super::{Act, Gui, Screen, SettingsRoom, accent, bright_bold, put, sel};
// The header's label moved to the strip with the rest of row 0; the
// shell's tests still reach it here.
#[cfg(test)]
pub(super) use super::strip::header_label;

/// The mark a password field draws for each character of its value, and of
/// an input method's composition in it.
const MASK: char = '•';

// ── State ───────────────────────────────────────────────────────────────────

/// What a background probe has said about one saved server so far.
enum Probe {
    Pending,
    Version(String),
    Unreachable,
}

/// Which page of the add flow is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormStage {
    /// Pick how to reach the server: standard, or Quick Connect.
    Choosing,
    /// Address plus credentials (also the shape edits and sign-ins wear).
    Direct,
    /// Servers found on this network, and a pairing code to paste.
    QuickConnect,
}

/// The add/edit form. The flavour with an `account` signs in at a server that
/// has asked for it, through the funnel, rather than validating on a one-shot
/// client.
pub(crate) struct Form {
    pub stage: FormStage,
    pub server: String,
    /// Whose sign-in this is, by the identity of its server: a peer's parent,
    /// for a peer has no accounts of its own. Where that stands is looked up
    /// as the form is sent and no sooner (`App::sign_in_address`): the port
    /// that asked may be another server's tunnel by then.
    pub account: Option<String>,
    pub username: String,
    pub password: String,
    pub self_signed: bool,
    pub public: bool,
    /// Direct: 0 server · 1 username · 2 password · 3 self-signed ·
    /// 4 public. Choosing: 0 standard · 1 Quick Connect.
    pub focus: usize,
    /// The pasted pairing code, and the Quick Connect cursor — an index
    /// into `found`, or `found.len()` for the paste row, which is last.
    pub code: String,
    pub row: usize,
    /// Servers found on this network, for the Quick Connect page.
    pub found: Vec<crate::discovery::DiscoveredServer>,
    /// The first of them on the page, which has room for [`FOUND_ROWS`], and
    /// whether the cursor is owed a look since a key moved it.
    pub scroll: usize,
    pub reveal: bool,
    pub searching: bool,
    /// The identity being edited, when this is an edit rather than an add.
    pub editing: Option<String>,
    pub submitting: bool,
    /// The number its last ask of a one-shot client went out under; none
    /// once it went a page back.
    sent: u64,
    /// Its sign-in went out without a password. Only that is answered by
    /// asking for one.
    sent_public: bool,
    pub error: Option<String>,
    /// Adopt the server as the session once it answers. Adds switch;
    /// edits save and stay.
    pub switch: bool,
    /// The URL whose plain-http warning has been said, and when it last held
    /// a press back: warn once, let the answer be yes.
    pub insecure_ack: Option<(String, Instant)>,
    /// The URL field reads but never takes a key: the bundled server's,
    /// whose address is the launcher's (contract clause 53), and a sign-in
    /// form's, whose server has asked.
    pub locked_url: bool,
}

/// The servers found that the Quick Connect page shows at a time.
const FOUND_ROWS: usize = 4;

impl Form {
    pub(crate) const FIELDS: usize = 5;

    fn add() -> Self {
        Form {
            stage: FormStage::Choosing,
            server: String::new(),
            account: None,
            username: String::new(),
            password: String::new(),
            self_signed: false,
            public: false,
            focus: 0,
            code: String::new(),
            row: 0,
            found: Vec::new(),
            scroll: 0,
            reveal: false,
            searching: false,
            editing: None,
            submitting: false,
            sent: 0,
            sent_public: false,
            error: None,
            switch: true,
            insecure_ack: None,
            locked_url: false,
        }
    }

    /// To sign in with an account of the server `account`, which has asked
    /// for it.
    fn sign_in(account: String, username: Option<String>, self_signed: bool) -> Self {
        Form {
            stage: FormStage::Direct,
            server: account.clone(),
            account: Some(account),
            username: username.unwrap_or_default(),
            self_signed,
            focus: 1,
            locked_url: true,
            ..Form::add()
        }
    }

    /// Whether this signs in at a server that has asked, and adds or edits
    /// none.
    fn signs_in(&self) -> bool {
        self.account.is_some()
    }

    /// The paste-a-code row sits after any discovered servers.
    fn paste_row(&self) -> usize {
        self.found.len()
    }

    /// Whether the wheel has left the found server that is lit off the page.
    fn row_unseen(&self) -> bool {
        self.row < self.found.len() && !(self.scroll..self.scroll + FOUND_ROWS).contains(&self.row)
    }

    /// Whether field `i` takes part in the focus cycle right now.
    fn focusable(&self, i: usize) -> bool {
        !((self.public && matches!(i, 1 | 2)) || (self.locked_url && i == 0))
    }

    fn step_focus(&mut self, forward: bool) {
        let n = Self::FIELDS;
        let mut next = self.focus;
        for _ in 0..n {
            next = if forward { (next + 1) % n } else { (next + n - 1) % n };
            if self.focusable(next) {
                break;
            }
        }
        self.focus = next;
    }

    fn value_mut(&mut self) -> Option<&mut String> {
        match self.focus {
            0 if self.locked_url => None,
            0 => Some(&mut self.server),
            1 => Some(&mut self.username),
            2 => Some(&mut self.password),
            _ => None,
        }
    }
}

/// The pairing modal: the code, plus both renderings — pixels where the
/// terminal draws them, half-blocks elsewhere.
pub(crate) struct Qr {
    pub code: String,
    pub lines: Vec<String>,
    pub art: Option<crate::tui::art::Art>,
    pub label: String,
}

/// One of the servers' dialogs, for [`show`].
enum Dialog {
    /// An Add, an Edit or a sign-in.
    Form(Box<Form>),
    /// The question before the server of this identity is removed.
    Confirm(String),
    Qr(Qr),
}

/// What the background threads send home.
enum Reply {
    Version { key: String, version: Option<String> },
    /// An Add's or an Edit's, by its form's number.
    Add(u64, Box<Outcome>),
}

struct Outcome {
    /// Normalized URL that was reached.
    url: String,
    username: Option<String>,
    token: Option<String>,
    self_signed: bool,
    switch: bool,
    editing: Option<String>,
    result: Result<(), String>,
}

/// A connected server that its parent lists no longer, or under another
/// number, while the session is on it.
pub(crate) struct HandOver {
    id: String,
    name: String,
    parent: String,
    /// The parent's servers of that name before its new list came.
    namesakes: Vec<String>,
    /// What the line at the bottom says of it.
    says: Option<String>,
    /// What the App said last of an answer of that server's ([`app_hears`]).
    answered: Option<String>,
}

/// A sign-in that a server asked for by itself, until it can open ([`settle`]).
struct Owed {
    /// Whose account signs in.
    account: String,
    /// The session had been up, and what the App says of its end stands.
    ran_out: bool,
    /// A window was up as it was last looked at. Whether a field has the keys
    /// under it, the frame without it is the first to tell.
    covered: bool,
}

pub(crate) struct ServersUi {
    /// The header dropdown is open.
    pub drop_open: bool,
    /// Row cursor in the room: a display position, or the add row at `len`.
    /// The light stays with the server there, wherever that goes in the list
    /// ([`lit_row`]).
    pub cursor: usize,
    /// That server, by its identity. None for the add row.
    lit: Option<String>,
    /// The first display row the room shows. The list scrolls (the
    /// review's finding: past a dozen entries the cursor walked onto rows
    /// never drawn and the add row was gone) — the wheel moves the window,
    /// and a key move asks the next draw to bring the cursor into view.
    pub scroll: usize,
    pub reveal: bool,
    /// The header dropdown's first shown row, for the same reason.
    pub drop_scroll: usize,
    pub form: Option<Form>,
    /// Remove confirmation, by the server's identity: a session saved while
    /// the question stands puts its server first in the list.
    pub confirm: Option<String>,
    /// When it was asked for: a press on its Remove within [`DOUBLE_CLICK`]
    /// of that is no answer.
    pub asked: Option<Instant>,
    pub qr: Option<Qr>,
    /// A switch in flight: the identity being adopted, for routing
    /// NeedsLogin into the form.
    pub switching: Option<String>,
    /// A pairing-code dial in flight. Held OUTSIDE the session until the
    /// tunnel answers: the code is only seated (and the old server's
    /// state shed) on Connected, or on the sign-in the tunnel asks for,
    /// so a bad code costs an error line, never the session that was
    /// playing.
    pub pending_code: Option<String>,
    /// The identity that code parsed to — what the dial is filed under,
    /// and what `TunnelUp` is matched against.
    pub pending_dial: Option<String>,
    /// How many codes were dialled, which is the last one's number: what it
    /// asks goes out under that, and is answered so ([`ApiCmd::Dial`]).
    dials: u64,
    /// Whose sign-in form was put away last: none opens by itself for that
    /// server again. More than one ask can be out as one is, and its tunnel
    /// is dialled again for as long as it is the session's.
    called_off: Option<String>,
    /// The sign-in that waits for the user's hands. One at a time: the last
    /// asked.
    owed: Option<Owed>,
    /// The session leaves a connected server that is no longer listed as it
    /// was, once the user's hands are free ([`hand_over`]).
    handing_over: Option<HandOver>,
    /// What is said once the switch to this server has landed, and whether it
    /// is an error. What fails meanwhile takes nothing of it.
    after: Option<(String, (String, bool))>,
    /// How many Adds and Edits were sent.
    asks: u64,
    versions: HashMap<String, Probe>,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
}

impl ServersUi {
    pub(crate) fn new() -> Self {
        let (tx, rx) = channel();
        ServersUi {
            drop_open: false,
            cursor: 0,
            lit: None,
            scroll: 0,
            reveal: false,
            drop_scroll: 0,
            form: None,
            confirm: None,
            asked: None,
            qr: None,
            switching: None,
            pending_code: None,
            pending_dial: None,
            dials: 0,
            called_off: None,
            owed: None,
            handing_over: None,
            after: None,
            asks: 0,
            versions: HashMap::new(),
            tx,
            rx,
        }
    }

    /// `ask` as it goes out: under the dial's number while a pasted code
    /// waits, whose it is then.
    fn numbered(&self, ask: ApiCmd) -> ApiCmd {
        match self.pending_dial {
            Some(_) => ApiCmd::Dial { dial: self.dials, ask: Box::new(ask) },
            None => ask,
        }
    }

    /// Whether the pasted code that waits is the one dialled as this.
    fn waits_for(&self, dial: u64) -> bool {
        self.pending_dial.is_some() && dial == self.dials
    }

    /// Whether what the form sent is waited for: only Cancel does anything
    /// then (contract clause 5).
    fn sending(&self) -> bool {
        self.form.as_ref().is_some_and(|form| form.submitting)
    }

    /// Whether any servers surface owns the pointer and keyboard.
    pub(crate) fn modal_open(&self) -> bool {
        self.form.is_some() || self.confirm.is_some() || self.qr.is_some()
    }

    /// Whether a thread of this layer's is out — a form's submit, a version
    /// probe — so the loop waits briskly for its answer (`kit::pace`).
    pub(crate) fn busy(&self) -> bool {
        self.sending() || self.versions.values().any(|probe| matches!(probe, Probe::Pending))
    }

    fn version_label(&self, key: &str) -> String {
        match self.versions.get(key) {
            Some(Probe::Pending) => "…".to_string(),
            Some(Probe::Version(v)) => format!("v{v}"),
            Some(Probe::Unreachable) | None => "—".to_string(),
        }
    }
}

// ── Opening the surfaces ────────────────────────────────────────────────────

/// Open the Manage Servers room and start version probes for every entry
/// that can be asked directly. A tunnel identity is not an address; the one
/// exception is the live session, whose loopback bridge can answer for it.
pub(crate) fn open_room(gui: &mut Gui) {
    gui.settings_room = Some(SettingsRoom::Servers);
    light(gui, 0);
    gui.servers.scroll = 0;
    // The Settings rows' cursor stows: their keys (Space, ← →) would flip
    // a hidden row under this room otherwise.
    gui.cursor = None;
    let entries: Vec<(String, bool, bool)> = gui
        .config
        .servers
        .iter()
        // A peer has no address of its own to ask.
        .filter(|s| s.peer.is_none())
        .map(|s| (s.url.clone(), s.self_signed, crate::quickconnect::is_tunnel_id(&s.url)))
        .collect();
    for (url, self_signed, tunnel) in entries {
        let target = if tunnel {
            let live = gui.app.connected
                && config::same_server(&gui.app.session.server_id, &url)
                && !gui.app.session.server.is_empty();
            if !live {
                continue;
            }
            gui.app.session.server.clone()
        } else {
            url.clone()
        };
        probe_version(gui, url, target, self_signed);
    }
}

fn probe_version(gui: &mut Gui, key: String, target: String, self_signed: bool) {
    if matches!(gui.servers.versions.get(&key), Some(Probe::Pending | Probe::Version(_))) {
        return;
    }
    gui.servers.versions.insert(key.clone(), Probe::Pending);
    let tx = gui.servers.tx.clone();
    std::thread::spawn(move || {
        let version = Client::new_with(&target, self_signed)
            .ok()
            .and_then(|c| c.server_info().ok())
            .and_then(|info| info.version);
        let _ = tx.send(Reply::Version { key, version });
    });
}

/// The one door of the servers' dialogs: one of them is up at a time, or one
/// had the keys under another. The server menu closes, and what was up goes
/// as its own way out has it go.
fn show(gui: &mut Gui, dialog: Dialog) {
    gui.servers.drop_open = false;
    (gui.servers.confirm, gui.servers.qr) = (None, None);
    if gui.servers.form.is_some() {
        close_form(gui);
    }
    match dialog {
        Dialog::Form(form) => gui.servers.form = Some(*form),
        Dialog::Confirm(url) => (gui.servers.confirm, gui.servers.asked) = (Some(url), Some(Instant::now())),
        Dialog::Qr(qr) => gui.servers.qr = Some(qr),
    }
}

fn show_form(gui: &mut Gui, form: Form) {
    show(gui, Dialog::Form(Box::new(form)));
}

pub(crate) fn open_add(gui: &mut Gui) {
    show_form(gui, Form::add());
}

fn open_edit(gui: &mut Gui, index: usize) {
    let Some(entry) = gui.config.servers.get(index) else { return };
    if crate::quickconnect::is_tunnel_id(&entry.url) {
        return; // a tunnel identity is not an editable address
    }
    let locked_url = is_bundled(gui, &entry.url);
    // Where nobody has an account, none is asked for. One known by a token
    // alone has one: a public save would let that go.
    let has_a_token = gui.app.servers.iter().any(|s| s.token.is_some() && config::same_server(&s.id, &entry.url));
    let public = entry.username.is_none() && !has_a_token;
    let form = Form {
        stage: FormStage::Direct,
        server: entry.url.clone(),
        username: entry.username.clone().unwrap_or_default(),
        self_signed: entry.self_signed,
        public,
        editing: Some(entry.url.clone()),
        switch: false,
        locked_url,
        // The address cannot take a key, so the cursor starts past it.
        focus: match (locked_url, public) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 3,
        },
        ..Form::add()
    };
    show_form(gui, form);
}

/// The Edit that is up was opened to sign in, as the MP3 Player page opens
/// one for a card whose server has refused this computer: on the account,
/// whether or not the entry has one.
pub(crate) fn edit_signs_in(gui: &mut Gui) {
    if let Some(form) = gui.servers.form.as_mut().filter(|form| form.editing.is_some()) {
        form.public = false;
        form.focus = 1;
    }
}

/// Whether `url` is the server this player was installed beside (contract
/// clauses 50–58): never offered for removal, its address read-only.
pub(crate) fn is_bundled(gui: &Gui, url: &str) -> bool {
    gui.app.bundled_server.as_deref().is_some_and(|b| config::same_server(b, url))
}

/// Whether the Manage Servers cursor rests on the bundled server's row.
pub(crate) fn cursor_on_bundled(gui: &Gui) -> bool {
    cursor_entry(gui).is_some_and(|entry| is_bundled(gui, &entry.url))
}

/// The tips line's word on the cursored row: a listed peer, a missing one,
/// or none of that.
pub(crate) fn cursor_peer_state(gui: &Gui) -> Option<bool> {
    cursor_entry(gui).and_then(|entry| entry.peer.as_ref().map(|p| p.missing))
}

/// Turn to the Quick Connect page and start a browse of this network.
/// mDNS has no "that's everyone" signal, so the reply lands whenever the
/// worker's listening window closes.
fn open_quick_connect(gui: &mut Gui) {
    if let Some(form) = gui.servers.form.as_mut() {
        form.stage = FormStage::QuickConnect;
        form.error = None;
        form.searching = true;
        form.found.clear();
        form.row = 0;
        form.scroll = 0;
    }
    gui.pend(vec![Effect::Discover]);
}

/// A discovered server is reachable directly — carry its address to the
/// standard page, where credentials and the checkboxes live. A code dialled
/// before is let go of, as by Back.
fn pick_discovered(gui: &mut Gui, index: usize) {
    let Some(form) = gui.servers.form.as_mut() else { return };
    let Some(server) = form.found.get(index) else { return };
    form.server = server.base_url.clone();
    form.password.clear();
    form.stage = FormStage::Direct;
    form.focus = 0;
    form.error = None;
    form.submitting = false;
    drop_dial(gui);
}

/// One page back: the add flow returns to the chooser, and a password typed
/// there is typed again, and warned of again; anything that arrived on the
/// Direct page directly (an edit, a sign-in) just closes.
fn form_back(gui: &mut Gui) {
    let Some(form) = gui.servers.form.as_mut() else { return };
    if form.signs_in() || form.editing.is_some() || form.stage == FormStage::Choosing {
        close_form(gui);
        return;
    }
    form.stage = FormStage::Choosing;
    form.submitting = false;
    form.sent = 0;
    form.password.clear();
    form.insecure_ack = None;
    form.error = None;
    form.focus = 0;
    drop_dial(gui);
}

/// The form put away, whichever way out was taken: what was typed goes with
/// it, and a dial of its own is called off. The line goes on asking for no
/// sign-in, over all that is said next.
fn close_form(gui: &mut Gui) {
    if let Some(account) = gui.servers.form.take().and_then(|form| form.account) {
        // One that waited behind it was for the same.
        gui.servers.owed.take_if(|owed| config::same_server(&owed.account, &account));
        gui.servers.called_off = Some(account);
        gui.note = None;
    }
    drop_dial(gui);
}

/// A dial walked away from must not ambush a later connect, and its tunnel
/// is not held any longer. Nor does the line go on asking for its sign-in.
/// What it has asked is answered all the same, under a number that nobody
/// waits for from here on ([`observe`]): the session has stayed what it was.
fn drop_dial(gui: &mut Gui) {
    gui.servers.pending_code = None;
    if gui.servers.pending_dial.take().is_some() {
        gui.note = None;
    }
    gui.app.tunnel_hold = None;
}

/// What to do where a server's pairing code is gone: words short enough for
/// the note line whole.
fn no_code() -> String {
    t!("gui.srv.no_code", quick = t!("gui.srv.method_qc")).to_string()
}

fn open_qr(gui: &mut Gui, index: usize) {
    let Some(entry) = gui.config.servers.get(index) else { return };
    let url = entry.url.clone();
    let label = crate::quickconnect::display_server(&url);
    let code = config::load_credentials()
        .ok()
        .and_then(|credentials| config::pairing_for(&credentials, &url));
    let Some(code) = code else {
        gui.note = Some((no_code(), true));
        return;
    };
    let qr = Qr {
        lines: crate::setup::qr_lines(&code).unwrap_or_default(),
        art: crate::setup::qr_art(&code),
        code,
        label,
    };
    show(gui, Dialog::Qr(qr));
}

// ── Config writes ───────────────────────────────────────────────────────────

/// Every server-list write loads fresh, mutates, saves, and hands the
/// fresh copy back to the Gui — so a stale in-memory config can never
/// undo what another flow (a connect's SaveSession, an exit-time
/// remember) has written since boot.
///
/// False where nothing was written, and the note line says why.
pub(crate) fn update_config(gui: &mut Gui, mutate: impl FnOnce(&mut Config)) -> bool {
    let Err(words) = write_config(gui, mutate) else { return true };
    if let Some(words) = words {
        // The answer of a server that is being gone to clears the line: a hide
        // or a forget can have sent the session to the parent just now.
        if let Some(id) = gui.servers.switching.clone() {
            say_there(gui, &id, Some(words.clone()));
        }
        gui.note = Some((words, true));
    }
    false
}

/// [`update_config`] for a form, which says why itself and stays: what was
/// typed is there still, but for the password.
fn update_config_from_form(gui: &mut Gui, mutate: impl FnOnce(&mut Config)) -> bool {
    let Err(words) = write_config(gui, mutate) else { return true };
    if let Some(form) = gui.servers.form.as_mut() {
        form.submitting = false;
        form.password.clear();
        form.error = words;
    }
    false
}

/// The write, or what to say of it.
fn write_config(gui: &mut Gui, mutate: impl FnOnce(&mut Config)) -> Result<(), Option<String>> {
    if !gui.config_ok {
        return Err(unsaved(gui));
    }
    gui.flush_prefs();
    let mut config = config::load().map_err(|e| Some(could_not_save(&e)))?;
    mutate(&mut config);
    config::save(&config).map_err(|e| Some(could_not_save(&e)))?;
    gui.config = config;
    // The settings are written again: that they were not before is no news
    // any more once the server gone to has answered.
    gui.servers.after.take_if(|(_, note)| anyone_says(note));
    Ok(())
}

/// What is said of a choice that is not kept, since the config would not
/// load as the player started and is not written over: nothing where it did.
pub(crate) fn unsaved(gui: &Gui) -> Option<String> {
    gui.config_fault.as_deref().map(could_not_save)
}

/// The first line of the fault: which file, and where in it. The parser
/// draws the place under that.
pub(super) fn could_not_save(fault: &str) -> String {
    t!("note.settings_save_failed", err = fault.lines().next().unwrap_or_default()).to_string()
}

/// The room's rows in display order — peers under their parent — as
/// indices into the stored list. They hold until the list is next written:
/// what is drawn and pressed later names its server ([`place_of`]).
fn order(gui: &Gui) -> Vec<usize> {
    config::grouped_order(&gui.config.servers)
}

/// Where the saved server of this identity stands in the stored list now.
/// None for one taken off it since.
pub(crate) fn place_of(gui: &Gui, id: &str) -> Option<usize> {
    gui.config.servers.iter().position(|e| config::same_server(&e.url, id))
}

/// The stored entry under display position `pos`.
fn stored_at(gui: &Gui, pos: usize) -> Option<usize> {
    order(gui).get(pos).copied()
}

/// The display position in the light: its server's, which a session saved
/// since may have put elsewhere in the list. Of one that is off the list, the
/// place that it had.
fn lit_row(gui: &Gui) -> usize {
    let order = order(gui);
    let stored = gui.servers.lit.as_ref().and_then(|id| place_of(gui, id));
    let row = stored.and_then(|stored| order.iter().position(|&i| i == stored));
    row.unwrap_or(gui.servers.cursor).min(order.len())
}

/// The light goes to display position `row`, and from then on with the server
/// that stands there.
fn light(gui: &mut Gui, row: usize) {
    gui.servers.cursor = row;
    gui.servers.lit = stored_at(gui, row).and_then(|i| gui.config.servers.get(i)).map(|entry| entry.url.clone());
}

/// The light goes along with its server, which is saved as `new` from now on.
pub(super) fn light_follows(gui: &mut Gui, old: &str, new: &str) {
    if let Some(renamed) = gui.servers.lit.as_ref().and_then(|id| config::renamed_identity(id, old, new)) {
        gui.servers.lit = Some(renamed);
    }
}

/// The entry the room's cursor rests on.
pub(crate) fn cursor_entry(gui: &Gui) -> Option<&config::ServerEntry> {
    stored_at(gui, lit_row(gui)).and_then(|i| gui.config.servers.get(i))
}

/// The parent's display name for a peer's "via" line.
pub(crate) fn parent_label(gui: &Gui, parent: &str) -> String {
    gui.config
        .servers
        .iter()
        .find(|e| config::same_server(&e.url, parent))
        .map(config::display_name)
        .unwrap_or_else(|| crate::quickconnect::display_server(parent))
}

fn make_default(gui: &mut Gui, index: usize) {
    let Some(entry) = gui.config.servers.get(index).cloned() else { return };
    if !config::selectable(&entry) {
        return;
    }
    let url = entry.url.clone();
    if update_config(gui, |config| config::set_default_server(config, Some(&url))) {
        let shown = config::display_name(&entry);
        gui.note = Some((t!("gui.srv.made_default", server = shown).to_string(), false));
        // Make default switches at once, not just on the next launch
        // (contract clause 15). The settings were read again: their order
        // may be another one.
        if let Some(index) = place_of(gui, &url) {
            switch_to(gui, index);
        }
    }
}

/// The connected server the session is on, as it is saved now: taken before
/// its parent's list is folded in, for [`no_longer_listed`].
pub(crate) fn browsed_peer(gui: &Gui) -> Option<HandOver> {
    let (parent, _) = gui.app.session.peer.as_ref()?;
    let id = &gui.app.session.server_id;
    let entry = gui.config.servers.iter().find(|e| config::same_server(&e.url, id))?;
    let peer = entry.peer.as_ref().filter(|peer| !peer.missing)?;
    let namesake = |e: &&config::ServerEntry| {
        e.peer.as_ref().is_some_and(|p| config::same_server(&p.parent, parent) && p.name == peer.name)
    };
    let namesakes = gui.config.servers.iter().filter(namesake).map(|e| e.url.clone()).collect();
    Some(HandOver { id: id.clone(), name: peer.name.clone(), parent: parent.clone(), namesakes, says: None, answered: None })
}

/// Its parent's list is folded in, and may name the server the session is on
/// no longer (contract clause 23). What came by itself moves nothing yet: the
/// line at the bottom says it, and [`hand_over`] waits for the user's hands.
/// One that was added again under another number is shared as before.
pub(crate) fn no_longer_listed(gui: &mut Gui, mut was: HandOver) {
    if listed_as(gui, &was.id) {
        return;
    }
    if listed_anew(gui, &was).is_none() {
        let words = t!("gui.srv.no_longer_shared", parent = parent_label(gui, &was.parent));
        let says = format!("{}: {words}", was.name);
        gui.note = Some((says.clone(), false));
        was.says = Some(says);
    }
    gui.servers.handing_over = Some(was);
}

/// Whether the connected server `id` is saved, and its parent lists it.
fn listed_as(gui: &Gui, id: &str) -> bool {
    let entry = gui.config.servers.iter().find(|e| config::same_server(&e.url, id));
    entry.is_some_and(|e| e.peer.as_ref().is_some_and(|peer| !peer.missing))
}

/// The entry of `was` under its new number, where its parent added it again.
fn listed_anew(gui: &Gui, was: &HandOver) -> Option<usize> {
    gui.config.servers.iter().position(|e| {
        config::selectable(e)
            && e.peer.as_ref().is_some_and(|p| config::same_server(&p.parent, &was.parent) && p.name == was.name)
            && !was.namesakes.iter().any(|url| config::same_server(url, &e.url))
    })
}

/// Whether the user is in the middle of something that a switch nobody asked
/// for would take from them: a window, a menu or a box of the GUI's, a dialog
/// or a field of the Stats page's or an Admin room's, which stand down with
/// the old server, Now Playing's word field or a picker lent to it; a field of a
/// Library room; or a pasted code is being dialled. What the MP3 Player tab has
/// open, a switch leaves alone.
pub(super) fn hands_full(gui: &Gui) -> bool {
    let page = gui.screen != Screen::Device && gui.page_has_esc();
    // The last frame tells of a field that has the keyboard, the App of a filter
    // and of Search's box, which it keeps open behind another screen.
    let field = gui.ui.caret_at().is_some() || gui.app.filtering || gui.app.editing_query;
    page || gui.line_dead() || (gui.screen == Screen::Library && field) || gui.servers.pending_dial.is_some()
}

/// Whether the note says why the session is to leave the server it is on, and
/// it has not yet.
pub(super) fn says_why_it_leaves(gui: &Gui) -> bool {
    let says = gui.servers.handing_over.as_ref().and_then(|was| was.says.as_ref());
    says.is_some() && gui.note.as_ref().map(|(said, _)| said) == says
}

/// Whether that note stays on the line over `words`, the App's: they are what the
/// server that is to be left has answered itself.
pub(super) fn why_stays_over(gui: &Gui, words: &str) -> bool {
    let answered = gui.servers.handing_over.as_ref().and_then(|was| was.answered.as_deref());
    answered == Some(words) && says_why_it_leaves(gui)
}

/// The App hears `event`. What it says of an answer of the server that the
/// session is to leave is no news over why it is to ([`why_stays_over`]); of
/// anything else it is: a song that does not play, a rating that was refused.
pub(crate) fn app_hears(gui: &mut Gui, event: Event) -> Vec<Effect> {
    let said = |gui: &Gui| gui.app.message.as_ref().map(|message| message.text.clone());
    let there = gui.servers.handing_over.as_ref().is_some_and(|was| is_answer_of(&event, &was.id));
    let before = there.then(|| said(gui));
    let effects = gui.app.apply_event(event);
    if let Some(before) = before {
        let now = said(gui);
        if let Some(was) = gui.servers.handing_over.as_mut().filter(|_| now != before) {
            was.answered = now;
        }
    }
    effects
}

/// Whether `event` is what `id`, the session's server, answered to what the
/// session or one of its rooms waited for. A playlist that it did not save is the
/// answer to a press.
fn is_answer_of(event: &Event, id: &str) -> bool {
    match event {
        Event::Connected { id: from, .. } | Event::ConnectFailed { id: from, .. } => config::same_server(from, id),
        Event::Failed { ask, .. } => !matches!(
            **ask,
            ApiCmd::SavePlaylist { .. } | ApiCmd::CreatePlaylist { .. } | ApiCmd::RenamePlaylist { .. } | ApiCmd::DeletePlaylist { .. }
        ),
        Event::SearchFailed { .. } | Event::DiscoverFailed { .. } => true,
        _ => false,
    }
}

/// Once a frame: the session leaves a server that is no longer listed as it
/// was, for the same one under its new number, in the folder it is in, or for
/// its parent. Not while the user's hands are full ([`hands_full`]): until then
/// the line says why, and says it again where words that took its place are
/// gone. And not at all once the user has gone elsewhere, or it is listed again.
/// True where something changed.
pub(crate) fn hand_over(gui: &mut Gui) -> bool {
    let Some(was) = &gui.servers.handing_over else { return false };
    let over = !config::same_server(&gui.app.session.server_id, &was.id) || listed_as(gui, &was.id);
    if hands_full(gui) && !over {
        if gui.note.is_some() || was.says.is_none() {
            return false;
        }
        gui.note = was.says.clone().map(|says| (says, false));
        return true;
    }
    // Once: a parent that cannot be gone to says so itself, and stays said.
    let Some(was) = gui.servers.handing_over.take() else { return false };
    if over {
        if was.says.is_some() && gui.note.as_ref().map(|(said, _)| said) == was.says.as_ref() {
            gui.note = None;
        }
    } else if let Some(index) = listed_anew(gui, &was) {
        let folder = gui.app.path.clone();
        switch_to(gui, index);
        gui.app.path = folder;
    } else {
        to_parent(gui, &was.id, was.says);
    }
    true
}

/// The session leaves the connected server `url` for its parent, where it is
/// on it: connected, connecting or down. `after` is said once the parent has
/// answered. False where it is on another, or stays: its parent is not saved
/// any more, or cannot be gone to, which [`switch_to`] says.
///
/// The switch reads the settings again: no index holds after it.
pub(crate) fn to_parent(gui: &mut Gui, url: &str, after: Option<String>) -> bool {
    let session = &gui.app.session;
    if !config::same_server(&session.server_id, url) {
        return false;
    }
    let Some((parent, _)) = session.peer.clone() else { return false };
    let Some(index) = place_of(gui, &parent) else { return false };
    switch_to(gui, index);
    let there = config::same_server(&gui.app.session.server_id, &parent);
    if there && let Some(words) = after {
        gui.servers.after = Some((parent, (words, false)));
    }
    there
}

/// The user hides or forgets the connected server `url`, which hands the session
/// to its parent first. True where the line has its words already: the switch's,
/// and `words` once it has landed, or why there is none.
fn leaves_for_its_parent(gui: &mut Gui, url: &str, words: &str) -> bool {
    // Settings that cannot be written hide and forget nothing.
    if !gui.config_ok {
        return false;
    }
    gui.note = None;
    to_parent(gui, url, Some(words.to_string()));
    gui.note.is_some()
}

/// Park a peer, or offer it again (contract clause 24). Hiding the one
/// being browsed hands the browser to its parent first.
fn set_hidden(gui: &mut Gui, index: usize, hidden: bool) {
    let Some(entry) = gui.config.servers.get(index).filter(|e| e.peer.is_some()) else { return };
    let url = entry.url.clone();
    let words = t!("gui.srv.hidden_note").to_string();
    let said = hidden && leaves_for_its_parent(gui, &url, &words);
    let saved = update_config(gui, |config| {
        config::set_peer_hidden(config, &url, hidden);
    });
    if saved && hidden && !said {
        gui.note = Some((words, false));
    }
}

/// The question before a server is removed, held by its identity; for the
/// one the player was installed beside, why there is none.
fn ask_to_remove(gui: &mut Gui, index: usize) {
    let Some(url) = gui.config.servers.get(index).map(|e| e.url.clone()) else { return };
    if is_bundled(gui, &url) {
        gui.note = Some((t!("gui.srv.bundled_note").to_string(), false));
    } else {
        show(gui, Dialog::Confirm(url));
    }
}

fn remove_server(gui: &mut Gui, index: usize) {
    let Some(entry) = gui.config.servers.get(index).cloned() else { return };
    let url = entry.url.clone();
    // A peer's record goes alone — Forget (contract clause 23) — and its
    // queued rows with it. The one being browsed hands the browser to its
    // parent first.
    if let Some(peer) = entry.peer.clone() {
        let words = t!("gui.srv.removed", server = peer.name).to_string();
        let said = leaves_for_its_parent(gui, &url, &words);
        let saved = update_config(gui, |config| {
            config.servers.retain(|e| !config::same_server(&e.url, &url));
        });
        if saved {
            // Its seed rows go too, pinned ones included — written soon
            // (auto-dj clause 66).
            let effects = gui.app.drop_peer_items(&peer.parent, peer.id);
            gui.pend(effects);
            gui.save_soon();
            gui.app.servers.retain(|s| !config::same_server(&s.id, &url));
            if !said {
                gui.note = Some((words, false));
            }
        }
        let rows = gui.config.servers.len();
        gui.servers.cursor = gui.servers.cursor.min(rows);
        return;
    }
    // An unreadable credentials file is left alone: writing defaults over
    // it would drop every other server's token and pairing code (the rule
    // every other writer follows) — the entry goes, its secrets stay put,
    // and that is said.
    let mut credentials = config::load_credentials().ok();
    let saved = update_config(gui, |config| {
        config::remove_server(config, credentials.as_mut().unwrap_or(&mut Default::default()), &url);
    });
    if saved {
        gui.app.unlisted.insert(url.clone());
        // Nobody waits for it any longer, nor for a peer of its.
        let gone = |id: &String| config::same_server(config::account_of(id), &url);
        if gui.servers.switching.as_ref().is_some_and(gone) {
            gui.servers.switching = None;
        }
        if gui.servers.owed.as_ref().is_some_and(|owed| gone(&owed.account)) {
            owes_nothing(gui);
        }
        let shown = crate::quickconnect::display_server(&url);
        let forgotten = credentials.is_some_and(|credentials| config::save_credentials(&credentials).is_ok());
        let says = if forgotten {
            t!("gui.srv.removed", server = shown)
        } else {
            t!("gui.srv.removed_not_signin")
        };
        gui.note = Some((says.to_string(), !forgotten));
        // Its queued tracks go with it, silently (contract clause 35), and
        // its seed rows, pinned ones included — written soon (auto-dj
        // clause 66).
        let effects = gui.app.drop_server_items(&url);
        gui.pend(effects);
        gui.save_soon();
        gui.app.servers.retain(|s| !config::same_server(&s.id, &url));
        gui.servers.versions.remove(&url);
    }
    let rows = gui.config.servers.len(); // the add row sits at len
    gui.servers.cursor = gui.servers.cursor.min(rows);
}

// ── Switching ───────────────────────────────────────────────────────────────

/// Saved entry `index` is chosen. Playback and the queue are untouched —
/// every row carries its own server (contract clause 11); the browser is what
/// changes. The session's own, chosen while it is down, is Try again: what
/// was searched there and the folder stay (contract clause 13).
pub(crate) fn switch_to(gui: &mut Gui, index: usize) {
    switch_with(gui, index, None);
}

/// [`switch_to`], with the sign-in just made where the file did not take it:
/// with what is filed the server would ask for the password again at once.
fn switch_with(gui: &mut Gui, index: usize, unfiled: Option<String>) {
    gui.servers.drop_open = false;
    let Some(entry) = gui.config.servers.get(index).cloned() else { return };
    if gui.app.connected && config::same_server(&gui.app.session.server_id, &entry.url) {
        return; // already there
    }
    let Some(mut chosen) = session_of(gui, &entry) else { return };
    chosen.token = unfiled.or(chosen.token);
    if gui.app.is_chosen_again(&chosen) {
        ask_again(gui, chosen);
    } else {
        adopt(gui, &entry, chosen);
    }
}

/// The session that the saved `entry` makes. None where it cannot be gone to:
/// it is not offered, or the line at the bottom has said why.
fn session_of(gui: &mut Gui, entry: &config::ServerEntry) -> Option<crate::tui::app::Session> {
    if !config::selectable(entry) {
        return None; // a parked or missing peer is not offered
    }
    // A peer is reached through its parent: the parent's address, token
    // and trust, the peer's own identity and place (contract clause 27).
    let (reach, peer) = match &entry.peer {
        Some(peer) => {
            let parent = gui
                .config
                .servers
                .iter()
                .find(|e| config::same_server(&e.url, &peer.parent))
                .cloned();
            let Some(parent) = parent else {
                gui.note = Some((t!("gui.srv.no_parent").to_string(), true));
                return None;
            };
            (parent, Some((peer.parent.clone(), peer.id)))
        }
        None => (entry.clone(), None),
    };
    let credentials = config::load_credentials().unwrap_or_default();
    let token = config::token_for(&credentials, &reach.url);
    let (server, tunnel_code) = if crate::quickconnect::is_tunnel_id(&reach.url) {
        let Some(code) = config::pairing_for(&credentials, &reach.url) else {
            gui.note = Some((no_code(), true));
            return None;
        };
        (String::new(), Some(code))
    } else {
        (reach.url.clone(), None)
    };
    Some(crate::tui::app::Session {
        server,
        server_id: entry.url.clone(),
        username: reach.username.clone(),
        token,
        tunnel_code,
        self_signed: reach.self_signed,
        peer,
    })
}

/// The session's own server, chosen while it does not answer: asked once more
/// with the sign-in, the trust and the code saved of it. Where those are on
/// their way, and are waited for, the answer is left to come.
fn ask_again(gui: &mut Gui, chosen: crate::tui::app::Session) {
    let waited_for = gui.servers.switching.as_ref().is_some_and(|id| config::same_server(id, &chosen.server_id));
    gui.app.take_as_saved(chosen);
    if !(gui.app.connecting && waited_for) {
        retry(gui);
    }
}

/// `chosen` takes the place of the session there is, and opens where it was
/// left.
fn adopt(gui: &mut Gui, entry: &config::ServerEntry, chosen: crate::tui::app::Session) {
    let unkept = keep_place(gui);
    at_the_top(gui);
    let effects = gui.app.adopt_server(chosen, entry.last_path.clone());
    gui.pend(effects);
    // The Stats page and the Admin rooms were the old server's: they stand
    // down now, not when the new one answers, so a switch that never lands
    // leaves nothing that reads or changes the old server under the new
    // one's name. Its Connected opens them again on the new server.
    super::stats::reopen(gui);
    super::admin::reopen(gui);
    wait_for(gui, entry.url.clone());
    say_there(gui, &entry.url, unkept);
    let shown = config::display_name(entry);
    gui.note = Some((t!("gui.srv.reaching", server = shown).to_string(), false));
}

/// A switch to `id` is out, or one more try at it. It wants its sign-in,
/// whatever was called off before.
fn wait_for(gui: &mut Gui, id: String) {
    // What could not be saved is not said yet: the one gone to since has not
    // answered.
    let unsaid = gui.servers.after.take().filter(|(_, note)| anyone_says(note));
    gui.servers.after = unsaid.map(|(_, note)| (id.clone(), note));
    gui.servers.switching = Some(id);
    gui.servers.called_off = None;
    owes_nothing(gui);
    // This press asks for the sign-in that may come of it.
    gui.pressed_at = None;
}

/// The outgoing session's place is worth keeping before it is replaced. The
/// words for the bar where it could not be.
#[must_use = "what could not be saved is said nowhere else"]
fn keep_place(gui: &mut Gui) -> Option<String> {
    if !gui.app.connected {
        return None;
    }
    gui.flush_prefs();
    let kept = crate::tui::remember(&gui.app);
    if let Ok(fresh) = config::load() {
        gui.config = fresh;
    }
    kept.err().map(|fault| could_not_save(&fault))
}

/// What went wrong on the way to `id` is said once that has answered:
/// "reaching…" stands first.
fn say_there(gui: &mut Gui, id: &str, words: Option<String>) {
    if let Some(words) = words {
        gui.servers.after = Some((id.to_string(), (words, true)));
    }
}

/// Whether that is said by whichever server answers next: what could not be
/// saved as one was left is ([`say_there`]). That a sign-in was not kept
/// ([`say_unkept`]) and why a server was gone to are said of that one alone.
fn anyone_says((words, failed): &(String, bool)) -> bool {
    *failed && *words != t!("gui.srv.signin_unsaved")
}

/// How far down the last server's Files was, and which page its Albums wall
/// was on, go with it: the next one's open at their top, as the list rooms
/// do.
fn at_the_top(gui: &mut Gui) {
    gui.files_view = Default::default();
    gui.albums.wall = Default::default();
}

/// The saved server `old` is `new` from now on, and what is kept of it under
/// its old address follows: all that the App holds, the light in the room, and
/// the session that waits to leave one of its connected servers
/// ([`hand_over`]). True where the session has to be connected anew
/// (`App::rename_server`).
fn follow_the_edit(gui: &mut Gui, old: &str, new: &str) -> bool {
    light_follows(gui, old, new);
    if let Some(was) = gui.servers.handing_over.as_mut() {
        for id in [&mut was.id, &mut was.parent].into_iter().chain(&mut was.namesakes) {
            if let Some(renamed) = config::renamed_identity(id, old, new) {
                *id = renamed;
            }
        }
    }
    gui.app.rename_server(old, new)
}

/// The edit just saved renamed the session's server, and it has to be
/// connected anew (`App::rename_server`), or signed in there as somebody else
/// ([`goes_on_as_saved`]): it is asked as it is saved now, at
/// its new address, with the token and the trust the edit left it, and opens
/// in the folder it is in where the session goes by the name that is saved.
/// That is a switch, and no Try again: what answers at another address may be
/// another server.
fn connect_renamed(gui: &mut Gui) {
    let unkept = keep_place(gui);
    gui.app.connected = false;
    let (picked, folder) = (gui.app.session.server_id.clone(), gui.app.path.clone());
    let saved = gui.config.servers.iter().find(|s| config::same_server(&s.url, &picked)).cloned();
    if let Some(entry) = saved
        && let Some(chosen) = session_of(gui, &entry)
    {
        // With another account now, it may not be that one's folder.
        let same_account = gui.app.session.username == chosen.username;
        adopt(gui, &entry, chosen);
        say_there(gui, &entry.url, unkept);
        if same_account {
            gui.app.path = folder;
        }
    }
}

/// The edit just saved is of the session's server, or its peer's parent; so is
/// an Add of the one whose session is up. That goes on with it
/// ([`goes_on_as_saved`]). With no session up it is asked again, with the token
/// and the trust it has now. The session kept the old ones, and Try again and
/// every song from there went with those. With another account it is a switch,
/// as it is where it is chosen (`App::is_chosen_again`).
fn ask_as_saved(gui: &mut Gui, url: &str) {
    let session = &gui.app.session;
    let asked = session.peer.as_ref().map_or(session.server_id.as_str(), |(parent, _)| parent.as_str());
    if !config::same_server(asked, url) {
        return;
    }
    let Some(saved) = gui.app.servers.iter().find(|s| config::same_server(&s.id, url)).cloned() else { return };
    if gui.app.connected {
        goes_on_as_saved(gui, &saved);
        return;
    }
    let another = session.username != saved.username;
    if !another && session.token == saved.token && session.self_signed == saved.self_signed {
        return;
    }
    if another {
        let entry = gui.config.servers.iter().find(|s| config::same_server(&s.url, &session.server_id)).cloned();
        if let Some(entry) = entry
            && let Some(chosen) = session_of(gui, &entry)
        {
            adopt(gui, &entry, chosen);
        }
        return;
    }
    let session = &mut gui.app.session;
    (session.token, session.username, session.self_signed) = (saved.token, saved.username, saved.self_signed);
    // One still out went with the old ones: the sign-in that it asks for is
    // let go by.
    gui.app.connecting = false;
    retry(gui);
}

/// The session that is up goes on with what the edit left of its server,
/// which is `saved` in the book now. The name is the session's at once: it is
/// written back with the folder as the server is left. Signed in as somebody
/// else it is connected anew, for the rooms are that one's then. Where the
/// file with the sign-ins cannot be read, the book has none, and nothing is
/// taken from it.
fn goes_on_as_saved(gui: &mut Gui, saved: &crate::tui::app::KnownServer) {
    if config::load_credentials().is_err() {
        return;
    }
    let app = &mut gui.app;
    let was = std::mem::replace(&mut app.session.username, saved.username.clone());
    let signed_in_anew = app.session.token != saved.token && !app.session_is_direct();
    if signed_in_anew && was != saved.username {
        connect_renamed(gui);
        return;
    }
    let moves = app.take_up_the_edit(saved);
    gui.pend(moves.into_iter().collect());
}

/// The room's "Try again", or the server chosen again ([`ask_again`]): the
/// same one, asked once more — the switch's own note and marker, so the answer
/// lands the way a switch's does.
fn retry(gui: &mut Gui) {
    let effects = gui.app.reconnect();
    // Its tunnel can be on its way already, by itself: that is waited for.
    if effects.is_empty() && !gui.app.connecting {
        return;
    }
    wait_for(gui, gui.app.session.server_id.clone());
    let shown = gui.app.server_display();
    gui.note = Some((t!("gui.srv.reaching", server = shown).to_string(), false));
    gui.pend(effects);
}

// ── The form's submit ───────────────────────────────────────────────────────

/// How long the plain-http warning stands before a press is its answer: past
/// the first repeat of a held key at Windows' slowest setting, and past a
/// double click's second half. Nobody has read it sooner. The window hands on
/// no repeat of Enter; in a terminal they look like presses, and the first of
/// them is an answer where the system waits longer than this before it.
const READ_FIRST: Duration = Duration::from_millis(1200);

/// Plain http past the local network puts the password on the wire in the
/// clear. Said once an address, and the answer may be yes, but not from the
/// press that raised it, which goes on arriving while it is held. Of a long
/// address the start is said, for the words after it are how to go on; the
/// field above has the whole.
fn warns_of_plain_http(gui: &mut Gui, server: &str) -> bool {
    if !crate::api::server_url::crosses_the_internet_unencrypted(server) {
        return false;
    }
    let Some(form) = gui.servers.form.as_mut() else { return false };
    let said = form.insecure_ack.as_ref().filter(|(address, _)| address == server);
    if said.is_some_and(|(_, last)| last.elapsed() >= READ_FIRST) {
        return false;
    }
    form.insecure_ack = Some((server.to_string(), Instant::now()));
    form.error = Some(t!("gui.srv.plain_http", server = super::bar::clip(server, 38)).to_string());
    true
}

pub(crate) fn submit_form(gui: &mut Gui) {
    // The pages before the Direct form settle without a snapshot.
    match gui.servers.form.as_ref().map(|f| (f.stage, f.submitting)) {
        None | Some((_, true)) => return,
        Some((FormStage::Choosing, _)) => {
            let focus = gui.servers.form.as_ref().is_some_and(|f| f.focus == 1);
            if focus {
                open_quick_connect(gui);
            } else if let Some(form) = gui.servers.form.as_mut() {
                form.stage = FormStage::Direct;
                form.focus = 0;
            }
            return;
        }
        Some((FormStage::QuickConnect, _)) => {
            let (row, on_paste, code) = {
                let Some(form) = gui.servers.form.as_ref() else { return };
                (form.row, form.row >= form.paste_row(), form.code.trim().to_string())
            };
            if !on_paste {
                pick_discovered(gui, row);
                return;
            }
            if code.is_empty() {
                if let Some(form) = gui.servers.form.as_mut() {
                    form.error = Some(t!("gui.srv.need_code").to_string());
                }
                return;
            }
            // The identity is in the code, so a code that does not parse
            // is refused here, before any dial.
            let id = match crate::quickconnect::parse_code(&code) {
                Ok(parsed) => parsed.server_id(),
                Err(e) => {
                    if let Some(form) = gui.servers.form.as_mut() {
                        form.error = Some(e);
                    }
                    return;
                }
            };
            // The dial rides the funnel: the api worker holds the tunnels,
            // and a dial that fails touches neither the current session nor
            // its tunnel. The code waits in `pending_code` — see the field's
            // note; `TunnelUp` connects through the tunnel it opened.
            if let Some(form) = gui.servers.form.as_mut() {
                form.submitting = true;
                form.error = None;
            }
            gui.servers.pending_code = Some(code.clone());
            gui.servers.pending_dial = Some(id.clone());
            gui.servers.dials += 1;
            // Held up until its Connected seats the session: a sign-in typed
            // on it can take longer than the idle release grace.
            gui.app.tunnel_hold = Some(id.clone());
            gui.pend(vec![Effect::Api(ApiCmd::TunnelOpen { id, credential: code.into() })]);
            return;
        }
        Some((FormStage::Direct, false)) => {}
    }

    // Snapshot first: everything below writes back through `gui`, so the
    // form's borrow must not outlive this block.
    let snapshot = {
        let Some(form) = gui.servers.form.as_mut() else { return };
        if form.submitting {
            return;
        }
        form.error = None;
        // A sign-in's was not typed: it is the identity of its server.
        if !form.signs_in() {
            form.server = match crate::api::server_url::normalize(&form.server) {
                Ok(server) => server,
                Err(message) => {
                    form.error = Some(message);
                    return;
                }
            };
        }
        let server = form.server.clone();
        let username = form.username.trim().to_string();
        if !form.public && username.is_empty() {
            form.error = Some(t!("gui.srv.need_username").to_string());
            return;
        }
        if !form.public && !form.signs_in() && form.editing.is_none() && form.password.is_empty()
        {
            form.error = Some(t!("gui.srv.need_password").to_string());
            return;
        }
        (
            server,
            username,
            form.public,
            form.self_signed,
            form.password.clone(),
            form.editing.clone(),
            form.switch,
            form.account.clone(),
        )
    };
    let (server, username, public, self_signed, password, editing, switch, account) =
        snapshot;

    // A sign-in goes through the funnel: the api worker installs the client,
    // Connected repoints the session, SaveSession persists.
    if let Some(account) = account {
        if !public && password.is_empty() {
            if let Some(form) = gui.servers.form.as_mut() {
                form.error = Some(t!("gui.srv.need_password").to_string());
            }
            return;
        }
        // Its tunnel is down: there is nowhere to send it, and what was typed
        // does not wait for one.
        let Some((server, local_token)) = gui.app.sign_in_address(&account) else {
            let offline = t!("gui.srv.offline", server = gui.app.server_name_of(&account)).to_string();
            if let Some(form) = gui.servers.form.as_mut() {
                form.error = Some(offline);
                form.password.clear();
            }
            return;
        };
        if !public && warns_of_plain_http(gui, &server) {
            return;
        }
        // At a pasted code's server the session is still another's, which
        // keeps the trust it has, and waits for nothing.
        if gui.servers.pending_dial.is_none() && config::same_server(&account, &gui.app.keep_session_owner()) {
            gui.app.session.self_signed = self_signed;
            gui.app.signing_in = true;
        }
        // A peer session's parent asked: the sign-in keeps the peer (clause 26).
        let peer = gui.app.peer_behind(&account);
        let ask = if public {
            ApiCmd::Connect { server, identity: account, token: None, self_signed, peer, local_token }
        } else {
            ApiCmd::Login { server, identity: account, username, password: password.into(), self_signed, local_token, peer }
        };
        let effect = Effect::Api(gui.servers.numbered(ask));
        if let Some(form) = gui.servers.form.as_mut() {
            form.submitting = true;
            form.sent_public = public;
            form.password.clear();
        }
        gui.pend(vec![effect]);
        return;
    }

    // An edit that types no password is an offline save: the entry's
    // spelling changes, nothing needs the network to be true.
    if let Some(old) = editing.clone()
        && !public
        && password.is_empty()
    {
        let username = (!username.is_empty()).then_some(username);
        let new_url = server.clone();
        let credentials = config::load_credentials();
        let moved = !config::same_server(&old, &new_url);
        let saved = update_config_from_form(gui, |config| {
            if let Some(entry) =
                config.servers.iter_mut().find(|s| config::same_server(&s.url, &old))
            {
                entry.url = new_url.clone();
                entry.self_signed = self_signed;
            }
            if moved {
                config::follow_rename(config, &old, &new_url);
            }
            if username.is_some() {
                config::set_username(config, &new_url, username.clone());
            }
        });
        if saved {
            let mut anew = false;
            let mut kept = true;
            if moved {
                // What the App holds under the old identity — queued rows,
                // owed plays, the session, the DJ — follows.
                anew = follow_the_edit(gui, &old, &new_url);
                // The token was issued to the same server under its old
                // spelling; it moves with the entry.
                kept = credentials.is_ok_and(|mut credentials| {
                    let Some(token) = config::token_for(&credentials, &old) else { return true };
                    config::store_token(&mut credentials, &old, None);
                    config::store_token(&mut credentials, &new_url, Some(token));
                    config::save_credentials(&credentials).is_ok()
                });
                gui.servers.versions.remove(&old);
            }
            // The book is reread, and not before the token has moved: read
            // without one, every row the queue has from there was refused.
            super::refresh_book(gui);
            let shown = crate::quickconnect::display_server(&new_url);
            gui.note = Some((t!("gui.srv.saved", server = shown).to_string(), false));
            gui.servers.form = None;
            if anew {
                connect_renamed(gui);
            } else {
                ask_as_saved(gui, &new_url);
            }
            if !kept {
                say_unkept(gui, &new_url);
            }
            if gui.settings_room == Some(SettingsRoom::Servers) {
                probe_version(gui, new_url.clone(), new_url, self_signed);
            }
        }
        return;
    }

    if !public && warns_of_plain_http(gui, &server) {
        return;
    }

    gui.servers.asks += 1;
    let sent = gui.servers.asks;
    if let Some(form) = gui.servers.form.as_mut() {
        form.submitting = true;
        form.sent = sent;
        form.password.clear();
    }
    let tx = gui.servers.tx.clone();
    let outcome_base = Outcome {
        url: server.clone(),
        username: (!public).then(|| username.clone()),
        token: None,
        self_signed,
        switch,
        editing,
        result: Ok(()),
    };
    std::thread::spawn(move || {
        let mut outcome = outcome_base;
        let attempt = (|| -> Result<Option<String>, String> {
            let mut client =
                Client::new_with(&server, self_signed).map_err(|e| e.to_string())?;
            if public {
                match client.ping() {
                    Ok(_) => Ok(None),
                    Err(ApiError::Unauthorized) => Err(t!("gui.srv.public_auth").to_string()),
                    Err(e) => Err(e.to_string()),
                }
            } else {
                match client.login(&username, &password) {
                    Ok(resp) => Ok(Some(resp.token)),
                    Err(ApiError::Unauthorized) => Err(t!("gui.srv.bad_login").to_string()),
                    Err(e) => Err(e.to_string()),
                }
            }
        })();
        match attempt {
            Ok(token) => outcome.token = token,
            Err(message) => outcome.result = Err(message),
        }
        let _ = tx.send(Reply::Add(sent, Box::new(outcome)));
    });
}

// ── Background replies ──────────────────────────────────────────────────────

/// Drain what the threads sent since the last pass; true when anything
/// came — a frame to draw.
pub(crate) fn poll(gui: &mut Gui) -> bool {
    let mut folded = false;
    loop {
        let reply = match gui.servers.rx.try_recv() {
            Ok(reply) => reply,
            Err(_) => return folded,
        };
        folded = true;
        match reply {
            Reply::Version { key, version } => {
                let state = version.map_or(Probe::Unreachable, Probe::Version);
                gui.servers.versions.insert(key, state);
            }
            // Called off, it fills no other form and opens no server.
            Reply::Add(sent, outcome) => {
                if gui.servers.form.as_ref().is_some_and(|f| f.submitting && f.sent == sent) {
                    apply_outcome(gui, *outcome);
                }
            }
        }
    }
}

fn apply_outcome(gui: &mut Gui, outcome: Outcome) {
    let Outcome { url, username, token, self_signed, switch, editing, result } = outcome;
    if let Some(form) = gui.servers.form.as_mut() {
        form.submitting = false;
        form.error = result.as_ref().err().cloned();
    }
    if result.is_err() {
        return;
    }
    // An unreadable credentials file is not written over with the one token
    // in hand: every other server's would go with it.
    let mut credentials = config::load_credentials().ok();
    let moved = editing.as_deref().is_some_and(|old| !config::same_server(old, &url));
    // Left out of it is the sign-in just made, or the one that is filed under
    // the address that was.
    let mut unkept = credentials.is_none() && (token.is_some() || moved);
    let saved = update_config_from_form(gui, |config| {
        match &editing {
            Some(old) => {
                if let Some(entry) =
                    config.servers.iter_mut().find(|s| config::same_server(&s.url, old))
                {
                    entry.url = url.clone();
                    entry.self_signed = self_signed;
                }
                // The URL is the identity (contract clause 1): the default,
                // the peers reached through it and the DJ's server follow.
                if moved {
                    config::follow_rename(config, old, &url);
                }
                config::set_username(config, &url, username.clone());
            }
            None => {
                // One listed already, before it goes to the front with it. In
                // public mode there are no accounts, so no name to sign in as.
                config::set_username(config, &url, username.clone());
                config::touch_server(config, &url, username.clone());
                if let Some(entry) =
                    config.servers.iter_mut().find(|s| config::same_server(&s.url, &url))
                {
                    entry.self_signed = self_signed;
                }
            }
        }
    });
    if !saved {
        return;
    }
    let mut anew = false;
    if let Some(old) = editing.as_deref().filter(|_| moved) {
        if let Some(credentials) = credentials.as_mut() {
            config::store_token(credentials, old, None);
        }
        gui.servers.versions.remove(old);
        // What the App holds under the old identity — queued rows, owed
        // plays, the session, the DJ — follows too.
        anew = follow_the_edit(gui, old, &url);
    }
    let unfiled = token.clone();
    if let Some(mut credentials) = credentials {
        config::store_token(&mut credentials, &url, token);
        unkept = config::save_credentials(&credentials).is_err();
    }
    // The book is reread with the token just saved, a server's whose address
    // stayed too: the old one is what it had.
    super::refresh_book(gui);

    gui.servers.form = None;
    // One that was added is in the light.
    if editing.is_none() {
        gui.servers.lit = Some(url.clone());
    }
    let shown = crate::quickconnect::display_server(&url);
    // The server whose session is up, added again, is no switch: that would
    // leave it as it was, with the sign-in it had.
    let there = gui.app.connected && config::same_server(&gui.app.session.server_id, &url);
    if switch && !there {
        if let Some(index) = place_of(gui, &url) {
            switch_with(gui, index, unfiled.filter(|_| unkept));
        }
    } else {
        gui.note = Some((t!("gui.srv.saved", server = shown).to_string(), false));
        if anew {
            connect_renamed(gui);
        } else {
            ask_as_saved(gui, &url);
        }
    }
    if unkept {
        say_unkept(gui, &url);
    }
    if gui.settings_room == Some(SettingsRoom::Servers) {
        probe_version(gui, url.clone(), url, self_signed);
    }
}

/// The line after `url` was saved without its sign-in: the server will ask
/// for it at the next start. Where it is being gone to, "reaching…" stands
/// first, and this once it has answered.
fn say_unkept(gui: &mut Gui, url: &str) {
    let note = (t!("gui.srv.signin_unsaved").to_string(), true);
    let reached = gui.servers.switching.clone().filter(|id| config::same_server(config::account_of(id), url));
    match reached {
        Some(id) => gui.servers.after = Some((id, note)),
        None => gui.note = Some(note),
    }
}

/// Whether the line says that ([`say_unkept`]).
pub(super) fn says_unkept(gui: &Gui) -> bool {
    gui.note.as_ref().is_some_and(|(said, _)| *said == t!("gui.srv.signin_unsaved"))
}

// ── Session events ──────────────────────────────────────────────────────────

/// Whose account the form that is up signs in with, where it is a sign-in's.
fn signs_in_for(gui: &Gui) -> Option<&str> {
    gui.servers.form.as_ref()?.account.as_deref()
}

/// Whether what is answered as `id` is asked with the account that the form
/// on screen signs in with: its server's, or a peer's of that.
fn signs_in_at(gui: &Gui, id: &str) -> bool {
    signs_in_for(gui).is_some_and(|account| config::same_server(account, config::account_of(id)))
}

/// Whether the form on screen is where what is answered as `id` was asked, the
/// dial's or the session's own. While a pasted code waits it is the code's: the
/// session's answer from the same server is none to it, nor the other way round.
fn of_the_form(gui: &Gui, id: &str, of_the_dial: bool) -> bool {
    of_the_dial == gui.servers.pending_dial.is_some() && signs_in_at(gui, id)
}

/// The form to sign in with `account`: with the name and the trust that are
/// saved of its server. The session has them of one that is not saved.
fn sign_in_form(gui: &Gui, account: String) -> Form {
    let entry = gui.config.servers.iter().find(|s| config::same_server(&s.url, &account));
    let session = config::same_server(&account, &gui.app.keep_session_owner()).then_some(&gui.app.session);
    let username = entry.and_then(|e| e.username.clone()).or_else(|| session.and_then(|s| s.username.clone()));
    let self_signed = entry.map_or(session.is_some_and(|s| s.self_signed), |e| e.self_signed);
    Form::sign_in(account, username, self_signed)
}

/// The session's server wants the sign-in of `account`, and nobody pressed
/// for its form: that is owed until [`settle`] opens it. Nothing else is
/// waited for meanwhile, and the line at the bottom has nothing newer.
fn owe(gui: &mut Gui, account: String, ran_out: bool) {
    gui.servers.switching = None;
    gui.servers.owed = Some(Owed { account, ran_out, covered: false });
    gui.note = None;
}

/// The sign-in that waited is wanted no longer: neither the shell nor the App
/// asks for it at the bottom. True where one of them did.
fn owes_nothing(gui: &mut Gui) -> bool {
    gui.servers.owed = None;
    let asks = [t!("gui.srv.sign_in"), t!("gui.srv.tunnel_signin")];
    let note = gui.note.take_if(|(said, _)| *said == asks[0]);
    let message = gui.app.message.take_if(|said| asks.iter().any(|ask| *ask == said.text));
    note.is_some() || message.is_some()
}

/// What the tips' row of a page says that has no line for notes, while a
/// sign-in waits for the user's hands.
pub(crate) fn waits(gui: &Gui) -> Option<String> {
    gui.servers.owed.as_ref().map(|_| t!("gui.srv.sign_in").to_string())
}

/// How long the hands rest before a sign-in opens by itself: with the field or
/// the window that had the keys gone, more of them can be on their way to it.
const AT_REST: std::time::Duration = std::time::Duration::from_secs(1);

/// Last in a pass, before it draws: the sign-in that is owed opens as the
/// user's hands are free, and the line at the bottom says until then that one waits
/// (contract clause 8). Gone is one whose server the session has left, or
/// asks again, or has signed in to since. True where something changed.
pub(crate) fn settle(gui: &mut Gui) -> bool {
    let Some(owed) = &gui.servers.owed else { return false };
    let app = &gui.app;
    let stands = !(app.connected || app.connecting || app.signing_in)
        && config::same_server(&owed.account, &app.keep_session_owner());
    let asks = t!("gui.srv.sign_in").to_string();
    let covered = !gui.free_for_a_window();
    let uncovered = !covered && owed.covered;
    let pressing = gui.pressed_at.is_some_and(|at| at.elapsed() < AT_REST);
    if stands && (covered || uncovered || pressing || gui.typing_words()) {
        let says = gui.note.is_none();
        if says {
            gui.note = Some((asks, false));
        }
        if let Some(owed) = &mut gui.servers.owed {
            owed.covered = covered;
        }
        return says || uncovered;
    }
    if !stands {
        return owes_nothing(gui);
    }
    let Some(owed) = gui.servers.owed.take() else { return false };
    let form = sign_in_form(gui, owed.account);
    show_form(gui, form);
    if !owed.ran_out {
        gui.note = Some((asks, false));
    }
    true
}

/// Watch the worker's session events go by, BEFORE the App applies them:
/// a server that asks for a sign-in has its form owed ([`settle`]), a pasted
/// code's at once. Each answers what asked it and nothing else, by the server
/// it names: the pasted code's dial, the switch, or the sign-in that the form
/// has sent (contract clause 13).
///
/// False for one that nobody after this is to have: the answer of a server
/// left before it came or of a dial called off, and what a dial's says to its
/// own form. The session that the App has asked none of them.
pub(crate) fn observe(gui: &mut Gui, event: &Event) -> bool {
    match event {
        Event::Dialled { dial, answer } => gui.servers.waits_for(*dial) && answered(gui, answer, true),
        event => answered(gui, event, false),
    }
}

/// [`observe`], with whose answer it is: the pasted code's, or the session's.
fn answered(gui: &mut Gui, event: &Event, of_the_dial: bool) -> bool {
    match event {
        Event::Connected { id, .. } => {
            let signed_in = of_the_form(gui, id, of_the_dial);
            // Of a server left before it answered: another was picked since,
            // or a pasted code's came up, whether that is still asked or not.
            if !of_the_dial && !gui.app.is_picked(id) {
                return false;
            }
            gui.servers.called_off = None;
            // The switch landed, the dial, or the sign-in: its note has
            // nothing more to say.
            if gui.servers.switching.take().is_some() || of_the_dial || signed_in {
                gui.note = None;
            }
            // Why it was gone to outlasts the "reaching…" that covered it.
            if let Some((to, note)) = gui.servers.after.take()
                && (config::same_server(&to, id) || anyone_says(&note))
            {
                gui.note = Some(note);
                // News over what the App says of this answer, though the line
                // has said the same since the press.
                gui.heard.note = None;
            }
            // A pasted code's server, seated by its answer alone, opens where
            // it was left. The one the session is on, paired again, stays
            // where it is.
            if !config::same_server(id, &gui.app.session.server_id) {
                if let Some(words) = keep_place(gui) {
                    gui.note = Some((words, true));
                }
                let saved = gui.config.servers.iter().find(|s| config::same_server(&s.url, id));
                gui.app.opens_at = saved.and_then(|s| s.last_path.clone());
                at_the_top(gui);
            } else if of_the_dial {
                gui.app.opens_at = Some(gui.app.path.clone());
            }
            // A pairing-code dial answered — THIS dial, not any Connected
            // that lands while a code waits (a launch dial finishing
            // meanwhile once took the code, and the other server's
            // pairing code was written over): the session the App
            // seats from this event is the tunnel's, so the code goes in
            // now — nothing later knows it — and the old server's browse
            // state is shed the way a switch sheds it (the queue stays).
            if of_the_dial {
                // Listed again where it had been removed: this asks for it.
                if let Some(dial) = gui.servers.pending_dial.take() {
                    gui.app.unlisted.retain(|gone| !config::same_server(gone, &dial));
                    // And in the light, once it is in the list.
                    gui.servers.lit = Some(dial);
                }
                gui.app.tunnel_hold = None;
                // Asked last, whatever was on its way before it.
                (gui.app.connecting, gui.app.signing_in) = (false, false);
                gui.app.session.self_signed = false;
                if let Some(code) = gui.servers.pending_code.take() {
                    gui.app.session.tunnel_code = Some(code);
                }
                gui.app.shed_server_state();
            }
            // The form this answers. One that is being filled in for another
            // server stays: it was gone with all that had been typed.
            if of_the_dial || signed_in {
                gui.servers.form = None;
            }
        }
        Event::ServersDiscovered(found) => {
            if let Some(form) = gui.servers.form.as_mut()
                && form.stage == FormStage::QuickConnect
            {
                // The TUI's cursor rule: someone mid-paste keeps their
                // place; otherwise the cursor lands on the first server.
                let entered_a_code = !form.code.trim().is_empty();
                form.searching = false;
                form.found = found.clone();
                form.row =
                    if entered_a_code { form.paste_row() } else { form.row.min(form.paste_row()) };
            }
        }
        // The tunnel a pasted code opened is up: connect through it, under
        // the identity the code named. The App keeps the tunnel itself.
        Event::TunnelUp { id, local_url, local_token }
            if gui.servers.pending_dial.as_deref() == Some(id.as_str()) =>
        {
            let ask = gui.servers.numbered(ApiCmd::Connect {
                server: local_url.clone(),
                identity: id.clone(),
                token: None,
                self_signed: false,
                peer: None,
                local_token: Some(local_token.clone()),
            });
            gui.pend(vec![Effect::Api(ask)]);
        }
        // A peer's own tunnel refused its guest token: nobody signs in there,
        // where a password would go to another operator's server. The App goes
        // on through the parent (contract clause 27), and the switch with it.
        Event::NeedsLogin { id, token, .. } if gui.app.guest_turned_away(token) => {
            if gui.servers.switching.is_some() {
                let note = t!("conn.renewing", server = gui.app.server_name_of(id));
                gui.note = Some((note.to_string(), false));
            }
        }
        // The server picked asks, by a switch, by Try again or as the player
        // starts; or the pasted code's; or the one the form on screen was
        // sent to without a password.
        Event::NeedsLogin { id, token, .. } => {
            // The form that signs in there is up already. Only what it sent
            // without a password is answered so, and no token went with it: one
            // with a password opens the server or fails. This is the answer to
            // an ask from before, and took what was being typed, or that
            // password's end.
            let of_the_form = of_the_form(gui, id, of_the_dial);
            if of_the_form
                && let Some(form) = gui.servers.form.as_mut()
                && !(form.submitting && form.sent_public && token.is_none())
            {
                // An older ask's failure had set it free, and stands on it as
                // if that were why the server does not open.
                if token.is_none() && std::mem::take(&mut form.sent_public) && form.public {
                    form.error = Some(t!("gui.srv.public_auth").to_string());
                }
                return !of_the_dial;
            }
            // For a peer its parent asks: that has the account and the trust.
            let asks = if of_the_dial { config::account_of(id).to_string() } else { gui.app.keep_session_owner() };
            if !of_the_dial && !of_the_form {
                let called_off = gui.servers.called_off.as_ref().is_some_and(|away| config::same_server(away, &asks));
                // One just taken off the list does not ask by itself.
                let taken_off = gui.servers.switching.is_none() && crate::tui::taken_off(&gui.app, &gui.config, &asks);
                if !called_off && !taken_off && gui.app.wants_sign_in(id, token) {
                    owe(gui, asks, false);
                }
                return true;
            }
            // From here on in the place of the form that asked, where it stands.
            if !of_the_dial {
                // Answered: once the form is put away, nothing waits.
                gui.servers.switching = None;
            }
            // A fresh dial's code is seated by the Connected the sign-in ends
            // in — its pending marker stays armed until then — never now,
            // into the session that is still another server's.
            let mut form = sign_in_form(gui, asks);
            // Its own ask, sent without a password: what was typed stays, and
            // what was said of the address is not said again. Taken here, a
            // dial's form becomes its sign-in where it stands: it is not put
            // away, which would let go of the code.
            if let Some(sent) = gui.servers.form.take().filter(|_| of_the_form) {
                (form.username, form.self_signed, form.insecure_ack) = (sent.username, sent.self_signed, sent.insecure_ack);
            }
            show_form(gui, form);
            let note = if of_the_dial { t!("gui.srv.tunnel_signin") } else { t!("gui.srv.sign_in") };
            gui.note = Some((note.to_string(), false));
            return !of_the_dial;
        }
        // A direct peer's wall refusing its guest token is renewed through
        // the parent by the App (contract clause 27): no sign-in form aimed
        // at the peer's own bridge, not even one just let go, and none at the
        // parent for a guest's 401 that lands after the move to its proxies.
        Event::Unauthorized { token } if gui.app.signed_out_by(token) => {
            // An established session went bad: the sign-in is offered for the
            // server we were already on. One taken off the list does not ask
            // by itself.
            let account = gui.app.keep_session_owner();
            if !crate::tui::taken_off(&gui.app, &gui.config, &account) {
                owe(gui, account, true);
            }
        }
        // Of the pasted code's server, of the one a switch waits for, or of
        // the one that the form's sign-in goes through. Any other's is no news
        // to them, a peer's own tunnel to its parent's sign-in neither.
        Event::TunnelFailed { id, why, .. } => {
            if gui.app.pending_tunnel.as_ref() == Some(id) {
                switch_failed(gui);
            }
            if signs_in_for(gui).is_some_and(|account| config::same_server(account, id)) {
                form_failed(gui, why);
            }
            if gui.servers.pending_dial.as_ref() == Some(id) {
                form_failed(gui, why);
                drop_dial(gui);
            }
        }
        // The dial's, by its number; the switch's or the sign-in's, by the server
        // it names. An `Event::Error` names none, and ends none of them.
        Event::ConnectFailed { id, why } => {
            let of_the_form = of_the_form(gui, id, of_the_dial);
            if !of_the_dial && gui.servers.switching.as_ref().is_some_and(|to| config::same_server(to, id)) {
                switch_failed(gui);
            }
            // Set free by an older ask's before it, the form does not take
            // this one, which can be what became of the password. The App says
            // it on the line, which asked for the sign-in over it. A dial's the
            // App does not hear: the form says it in the place of the other.
            if of_the_form
                && let Some(form) = gui.servers.form.as_mut().filter(|form| !form.submitting)
            {
                if !of_the_dial {
                    gui.note = None;
                } else if form.error.is_some() {
                    form.error = Some(why.clone());
                }
            }
            if of_the_dial || of_the_form {
                form_failed(gui, why);
            }
            return !of_the_dial;
        }
        _ => {}
    }
    true
}

/// A switch (or a retry) whose server would not answer: its "reaching…"
/// note has nothing more to say — the App's own error takes the line, and
/// the room says the server is offline (contract clause 13).
fn switch_failed(gui: &mut Gui) {
    if gui.servers.switching.take().is_some() {
        gui.note = None;
    }
}

/// A dial (or a connect) that failed leaves the session exactly as it was —
/// the code never reached it. The error lands on the form, which can be sent
/// again: a password typed wrong does not cost the code. It is kept until the
/// form is closed.
fn form_failed(gui: &mut Gui, message: &str) {
    let dialling = gui.servers.pending_code.is_some();
    if let Some(form) = gui.servers.form.as_mut()
        && (form.signs_in() || dialling)
        && form.submitting
    {
        form.submitting = false;
        form.error = Some(message.to_string());
    }
}

// ── Acting ──────────────────────────────────────────────────────────────────

/// A verb on the saved server `id`, where it stands in the list now. One
/// taken off it since the verb was drawn is let be.
fn at_server(gui: &mut Gui, id: &str, verb: fn(&mut Gui, usize)) {
    if let Some(index) = place_of(gui, id) {
        verb(gui, index);
    }
}

/// The servers side of [`Gui::act`]. Returns true when the act was one of
/// ours.
pub(crate) fn act(gui: &mut Gui, act: &Act) -> bool {
    match act {
        Act::SrvMenu => {
            gui.servers.drop_open = !gui.servers.drop_open;
            gui.servers.drop_scroll = 0;
        }
        Act::SrvCloseDrop => gui.servers.drop_open = false,
        Act::SrvRetry => retry(gui),
        Act::SrvAdd => open_add(gui),
        Act::SrvRow(i) => light(gui, *i),
        Act::SrvSwitch(id) => at_server(gui, id, switch_to),
        Act::SrvHide(id) => at_server(gui, id, |gui, index| set_hidden(gui, index, true)),
        Act::SrvShow(id) => at_server(gui, id, |gui, index| set_hidden(gui, index, false)),
        Act::SrvEdit(id) => at_server(gui, id, open_edit),
        Act::SrvDefault(id) => at_server(gui, id, make_default),
        Act::SrvQr(id) => at_server(gui, id, open_qr),
        Act::SrvRemove(id) => at_server(gui, id, ask_to_remove),
        Act::SrvConfirm(yes) => {
            // The second half of the double click that asked is no yes.
            if *yes && gui.servers.asked.is_some_and(|asked| asked.elapsed() < DOUBLE_CLICK) {
                return true;
            }
            if let Some(url) = gui.servers.confirm.take()
                && *yes
            {
                at_server(gui, &url, remove_server);
            }
        }
        // What was sent stands as it went, whatever is pressed.
        Act::FormFocus(_)
        | Act::FormToggle(_)
        | Act::FormMethod(_)
        | Act::FormPick(_)
        | Act::FormBack
        | Act::FormSubmit
            if gui.servers.sending() => {}
        Act::FormFocus(i) => {
            if let Some(form) = gui.servers.form.as_mut() {
                // On the Quick Connect page the one focus is the row
                // cursor (the paste card registers its own row index);
                // on the others it is the field cycle.
                if form.stage == FormStage::QuickConnect {
                    form.row = (*i).min(form.paste_row());
                } else if form.focusable(*i) {
                    form.focus = *i;
                }
            }
        }
        Act::FormToggle(i) => {
            if let Some(form) = gui.servers.form.as_mut() {
                match i {
                    3 => form.self_signed = !form.self_signed,
                    _ => {
                        form.public = !form.public;
                        if form.public && matches!(form.focus, 1 | 2) {
                            form.focus = 0;
                        }
                    }
                }
                form.focus = (*i).min(Form::FIELDS - 1);
            }
        }
        Act::FormMethod(i) => {
            if let Some(form) = gui.servers.form.as_mut() {
                form.focus = (*i).min(1);
            }
            if *i == 1 {
                open_quick_connect(gui);
            } else if let Some(form) = gui.servers.form.as_mut() {
                form.stage = FormStage::Direct;
                form.focus = 0;
            }
        }
        Act::FormPick(i) => pick_discovered(gui, *i),
        Act::FormBack => form_back(gui),
        Act::FormSubmit => submit_form(gui),
        Act::FormCancel => close_form(gui),
        Act::QrClose => gui.servers.qr = None,
        Act::Guard => {}
        _ => return false,
    }
    true
}

/// The keys of the servers window that is up, for the footer.
pub(crate) fn tips(gui: &Gui) -> std::borrow::Cow<'static, str> {
    if gui.servers.qr.is_some() {
        return t!("gui.tips.srv_qr");
    }
    if let Some(url) = &gui.servers.confirm {
        // By the word that its answer has.
        let peer = gui.config.servers.iter().any(|e| e.peer.is_some() && config::same_server(&e.url, url));
        let verb = if peer { t!("gui.srv.act_forget") } else { t!("gui.srv.act_remove") };
        return t!("gui.tips.srv_confirm", verb = verb);
    }
    // On its way a form has the one key too, whichever page it is on.
    if gui.servers.sending() {
        return t!("gui.tips.srv_qr");
    }
    match gui.servers.form.as_ref().map(|form| form.stage) {
        Some(FormStage::Choosing) => t!("gui.tips.srv_choose"),
        Some(FormStage::QuickConnect) => t!("gui.tips.srv_quick"),
        Some(FormStage::Direct) | None => t!("gui.tips.form"),
    }
}

/// The servers side of the key handler: Some(quit) when a servers surface
/// owned the key, None to fall through. Runs before everything except
/// ctrl+c, so an open modal really owns the keyboard.
pub(crate) fn handle_key(gui: &mut Gui, key: ratatui::crossterm::event::KeyEvent) -> Option<bool> {
    use ratatui::crossterm::event::KeyCode;

    if gui.servers.qr.is_some() {
        if matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) {
            gui.servers.qr = None;
        }
        return Some(false);
    }

    if gui.servers.confirm.is_some() {
        match key.code {
            // The key is nobody's second click, however soon.
            KeyCode::Char('y') => {
                gui.servers.asked = None;
                gui.act(Act::SrvConfirm(true));
            }
            // Enter answers with the button that is lit, the safe one.
            KeyCode::Char('n') | KeyCode::Enter | KeyCode::Esc => {
                gui.act(Act::SrvConfirm(false));
            }
            _ => {}
        }
        return Some(false);
    }

    if gui.servers.form.is_some() {
        if gui.servers.sending() {
            if key.code == KeyCode::Esc {
                close_form(gui);
            }
            return Some(false);
        }
        let (stage, focus) = {
            let Some(form) = gui.servers.form.as_ref() else { return Some(false) };
            (form.stage, form.focus)
        };
        match stage {
            FormStage::Choosing => match key.code {
                KeyCode::Esc => form_back(gui),
                KeyCode::Enter => submit_form(gui),
                KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::BackTab => {
                    if let Some(form) = gui.servers.form.as_mut() {
                        form.focus = 1 - form.focus.min(1);
                    }
                }
                _ => {}
            },
            FormStage::QuickConnect => match key.code {
                KeyCode::Esc => form_back(gui),
                KeyCode::Enter => match gui.servers.form.as_mut() {
                    // A key acts on what is seen: the first shows the row.
                    Some(form) if form.row_unseen() => form.reveal = true,
                    _ => submit_form(gui),
                },
                KeyCode::Up => {
                    if let Some(form) = gui.servers.form.as_mut() {
                        form.row = form.row.saturating_sub(1);
                        form.reveal = true;
                    }
                }
                KeyCode::Down | KeyCode::Tab => {
                    if let Some(form) = gui.servers.form.as_mut() {
                        form.row = (form.row + 1).min(form.paste_row());
                        form.reveal = true;
                    }
                }
                KeyCode::Backspace => {
                    if let Some(form) = gui.servers.form.as_mut() {
                        form.code.pop();
                    }
                }
                KeyCode::Char(_) => {
                    // Typing anywhere means "I have a code", the TUI's rule.
                    if let Some(c) = typed_letter(key)
                        && let Some(form) = gui.servers.form.as_mut()
                    {
                        form.row = form.paste_row();
                        form.code.push(c);
                    }
                }
                _ => {}
            },
            FormStage::Direct => match key.code {
                KeyCode::Esc => form_back(gui),
                KeyCode::Enter => submit_form(gui),
                KeyCode::Tab | KeyCode::Down => {
                    if let Some(form) = gui.servers.form.as_mut() {
                        form.step_focus(true);
                    }
                }
                KeyCode::BackTab | KeyCode::Up => {
                    if let Some(form) = gui.servers.form.as_mut() {
                        form.step_focus(false);
                    }
                }
                KeyCode::Char(' ') if focus >= 3 => {
                    gui.act(Act::FormToggle(focus));
                }
                KeyCode::Backspace => {
                    if let Some(form) = gui.servers.form.as_mut()
                        && let Some(value) = form.value_mut()
                    {
                        value.pop();
                    }
                }
                KeyCode::Char(_) => {
                    if let Some(c) = typed_letter(key)
                        && let Some(form) = gui.servers.form.as_mut()
                        && let Some(value) = form.value_mut()
                    {
                        value.push(c);
                    }
                }
                _ => {}
            },
        }
        return Some(false);
    }

    if gui.servers.drop_open {
        if key.code == KeyCode::Esc {
            gui.servers.drop_open = false;
            return Some(false);
        }
        gui.servers.drop_open = false; // any other key falls through, closed
        return None;
    }

    // The queue panel holds the keys: the room yields them.
    if gui.queue_open && gui.app.focus == crate::tui::app::Focus::Queue {
        return None;
    }

    if gui.in_settings_room(SettingsRoom::Servers) {
        let rows = gui.config.servers.len(); // + the add row at `rows`
        // The cursor walks display order (peers under their parent); the
        // verbs key on the stored entry under it.
        let at = lit_row(gui);
        let stored = stored_at(gui, at);
        let entry = stored.and_then(|i| gui.config.servers.get(i)).cloned();
        let peer = entry.as_ref().and_then(|e| e.peer.clone());
        match key.code {
            // An armed pick's first, by the shell (sonic-path clause 12).
            KeyCode::Esc if gui.app.capture.is_some() => return None,
            KeyCode::Esc => gui.settings_room = None,
            KeyCode::Down => {
                light(gui, (at + 1).min(rows));
                gui.servers.reveal = true;
            }
            KeyCode::Up => {
                light(gui, at.saturating_sub(1));
                gui.servers.reveal = true;
            }
            KeyCode::Enter => match stored {
                Some(index) => switch_to(gui, index),
                None => open_add(gui),
            },
            KeyCode::Char('e') => {
                if let Some(index) = stored.filter(|_| peer.is_none()) {
                    open_edit(gui, index);
                }
            }
            KeyCode::Char('d') => {
                if let Some(index) = stored {
                    make_default(gui, index);
                }
            }
            KeyCode::Char('p') => {
                if let Some(index) = stored
                    && entry.as_ref().is_some_and(|s| crate::quickconnect::is_tunnel_id(&s.url))
                {
                    open_qr(gui, index);
                }
            }
            KeyCode::Char('h') => {
                if let (Some(index), Some(peer)) = (stored, peer.as_ref())
                    && !peer.missing
                {
                    set_hidden(gui, index, !peer.hidden);
                }
            }
            KeyCode::Char('x') => match (stored, peer.as_ref()) {
                // A listed peer is the parent admin's data: no removal.
                (Some(_), Some(peer)) if !peer.missing => {}
                (Some(index), _) => ask_to_remove(gui, index),
                (None, _) => {}
            },
            _ => return None,
        }
        return Some(false);
    }

    None
}

// ── Drawing ─────────────────────────────────────────────────────────────────

/// What a room says while no session is up, for either face to draw: the
/// cells' [`draw_disconnected`] draws it, and the browse rooms' egui face in
/// points (src/gui/browse/egui_view.rs).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Disconnected {
    /// A connect is out: "reaching…" (`busy.reaching`), in the accent.
    Reaching,
    /// A server is named and does not answer: the line naming it
    /// (`gui.srv.offline`) in the gold, led by "! " as every gold line is,
    /// the hint under it, dim, and Try again (`gui.srv.retry`,
    /// `Act::SrvRetry`).
    Offline { line: String, hint: String },
    /// None is named: the line saying so (`gui.no_server`), dim, and Add a
    /// server (`gui.srv.add`, `Act::SrvAdd`), the way in.
    NoServer { line: String },
}

/// What a room says while no session is up, in the locale's words: the
/// connect that is out, the named server that would not answer, or none
/// named at all.
pub(crate) fn disconnected_view(gui: &Gui) -> Disconnected {
    if gui.app.connecting {
        return Disconnected::Reaching;
    }
    let named = !gui.app.session.server_id.is_empty() || !gui.app.session.server.is_empty();
    if named {
        let server = gui.app.server_display();
        Disconnected::Offline {
            // Every gold line leads with "! " (the 2026-12-01 ruling); it is
            // put here, in the one view, so neither face adds its own.
            line: crate::kit::warned(&t!("gui.srv.offline", server = server)),
            hint: t!("gui.srv.offline_hint").to_string(),
        }
    } else {
        Disconnected::NoServer { line: t!("gui.no_server").to_string() }
    }
}

/// What a room shows while no session is up ([`disconnected_view`]), `gap`
/// rows under `content`'s top: "reaching…" while a connect is out; the
/// server that would not answer, in words, with a way to try again — the
/// selection stands and the header keeps the picker (contract clause 13);
/// or, with no server at all, the way in. The queue's transport keeps
/// working throughout (clause 11): its rows carry their own servers.
pub(crate) fn draw_disconnected(frame: &mut Frame, gui: &mut Gui, content: Rect, gap: u16) {
    let (x, y, width) = (content.x, content.y + gap, content.width as usize);
    let at = Rect { x, y: y + 3, width: content.width, height: 3 };
    match disconnected_view(gui) {
        Disconnected::Reaching => {
            put(frame, x, y, &super::bar::clip(&t!("busy.reaching"), width), accent());
        }
        Disconnected::Offline { line, hint } => {
            put(frame, x, y, &super::bar::clip(&line, width), Style::default().fg(th().gold));
            put(frame, x, y + 1, &super::bar::clip(&hint, width), dim());
            crate::kit::tall_button(frame, &mut gui.ui, at, &t!("gui.srv.retry"), true, Act::SrvRetry);
        }
        Disconnected::NoServer { line } => {
            put(frame, x, y, &super::bar::clip(&line, width), dim());
            // The way in, right where the absence is explained.
            crate::kit::tall_button(frame, &mut gui.ui, at, &t!("gui.srv.add"), true, Act::SrvAdd);
        }
    }
}

/// The server menu while it is open, for either face to draw: the servers
/// that can be picked, grouped — a peer under the server it is reached
/// through — then the add row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuView {
    pub rows: Vec<MenuRow>,
    /// The add row's words; the cells set "+ " before them.
    pub add: String,
    /// The first row shown, which the wheel moves (`wheel_dropdown`).
    pub scroll: usize,
}

/// A server's row: `Act::SrvSwitch(id)` on a press. `current` is the
/// session's server, answering or not — the choice stands; `default` the
/// one the player starts on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuRow {
    /// The server's identity.
    pub id: String,
    /// A server's display name, or a peer's own name.
    pub name: String,
    pub peer: Option<MenuPeer>,
    pub current: bool,
    pub default: bool,
}

/// A peer's tail after its name: "direct" while its own tunnel is up
/// (contract clause 27), then the server it is reached through.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuPeer {
    pub direct: Option<String>,
    pub via: String,
}

impl MenuRow {
    /// The row's words as the cells set them: a peer's behind `branch`,
    /// its "direct" mark first, so a clipped row still shows it.
    fn label(&self, branch: &str) -> String {
        match &self.peer {
            Some(peer) => {
                let direct = peer.direct.as_ref().map(|d| format!("{d} · ")).unwrap_or_default();
                format!("{branch} {} · {direct}{}", self.name, peer.via)
            }
            None => self.name.clone(),
        }
    }
}

/// The menu as the Gui stands, or None while it is closed. Only what can
/// be picked (contract clause 12), in the room's order.
pub(crate) fn menu_view(gui: &Gui) -> Option<MenuView> {
    if !gui.servers.drop_open {
        return None;
    }
    let rows = order(gui)
        .into_iter()
        .filter_map(|i| {
            let s = gui.config.servers.get(i)?;
            if !config::selectable(s) {
                return None;
            }
            let current = config::same_server(&gui.app.session.server_id, &s.url);
            let default = gui
                .config
                .default_server
                .as_deref()
                .is_some_and(|d| config::same_server(d, &s.url));
            let (name, peer) = match &s.peer {
                Some(peer) => {
                    let direct = peer_is_direct(gui, &s.url).then(|| t!("gui.srv.direct").to_string());
                    let via = t!("gui.srv.via", parent = parent_label(gui, &peer.parent)).to_string();
                    (peer.name.clone(), Some(MenuPeer { direct, via }))
                }
                None => (config::display_name(s), None),
            };
            Some(MenuRow { id: s.url.clone(), name, peer, current, default })
        })
        .collect();
    Some(MenuView { rows, add: t!("gui.srv.add").to_string(), scroll: gui.servers.drop_scroll })
}

/// The dropdown under the header label: every saved server, then the add
/// row. Drawn (and registered) after everything else so its rows win the
/// pointer — with a whole-screen guard underneath so a stray click only
/// closes it.
pub(crate) fn draw_dropdown(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    let Some(view) = menu_view(gui) else { return };
    gui.ui.click(area, Act::SrvCloseDrop);

    let branch = if legacy_conhost() { "+" } else { "└" };
    let entries: Vec<(&String, String, bool, bool)> =
        view.rows.iter().map(|row| (&row.id, row.label(branch), row.current, row.default)).collect();
    let add_label = format!("+ {}", view.add);
    let widest = entries
        .iter()
        .map(|(_, label, _, _)| crate::kit::width(label) + 4)
        .chain([crate::kit::width(&add_label) + 2])
        .max()
        .unwrap_or(20);
    // Wide enough for a peer's row with its marks; the 100-column floor
    // still leaves the files pane's crumb visible beside it.
    let width = (widest as u16 + 4).clamp(24, 60).min(area.width.saturating_sub(2));
    let height = entries.len() as u16 + 3;
    let x = area.width.saturating_sub(width + 1);
    let rect = Rect { x, y: 1, width, height: height.min(area.height.saturating_sub(8)) };
    // Over the queue's first rows: the covers it touches draw as text
    // next frame (`Surface::overlay`), the rest stay pixels.
    gui.ui.overlay(rect);

    crate::kit::blank(frame, rect);
    let block = ratatui::widgets::Block::default()
        .borders(ratatui::widgets::Borders::ALL)
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(dim());
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let marker = super::forward_glyph();
    let star = super::star_glyph();
    // The rows that fit, from the wheel's scroll: past a dozen servers the
    // list ran under the frame's edge with no way to the rest.
    let fit = (inner.height as usize).max(1);
    let total = entries.len() + 1;
    gui.servers.drop_scroll = gui.servers.drop_scroll.min(total.saturating_sub(fit));
    let scroll = gui.servers.drop_scroll;
    for (row, (id, label, current, default)) in entries.iter().enumerate().skip(scroll).take(fit) {
        let y = inner.y + (row - scroll) as u16;
        let row = Rect { x: inner.x, y, width: inner.width, height: 1 };
        let hover = gui.ui.hovers(row);
        let style = match (current, hover) {
            (true, _) => Style::default().fg(th().accent).add_modifier(Modifier::BOLD),
            (false, true) => bright_bold(),
            (false, false) => Style::default(),
        };
        let lead = if *current { marker } else { " " };
        let shown = super::bar::clip(label, inner.width as usize - 4);
        put(frame, inner.x, y, &format!("{lead} {shown}"), style);
        if *default {
            put(frame, inner.right().saturating_sub(1), y, star, Style::default().fg(th().gold));
        }
        gui.ui.click(row, Act::SrvSwitch((*id).clone()));
    }
    let add_pos = entries.len();
    if add_pos >= scroll && add_pos < scroll + fit {
        let add_y = inner.y + (add_pos - scroll) as u16;
        let row = Rect { x: inner.x, y: add_y, width: inner.width, height: 1 };
        let hover = gui.ui.hovers(row);
        put(frame, inner.x + 2, add_y, &add_label, if hover { bright_bold() } else { dim() });
        gui.ui.click(row, Act::SrvAdd);
    }
}

/// The Manage Servers room, in the Settings content column.
/// Whether a peer's own tunnel is up — its bytes no longer cross the parent.
fn peer_is_direct(gui: &Gui, identity: &str) -> bool {
    matches!(gui.app.tunnels.get(identity), Some(crate::tui::app::TunnelState::Up { .. }))
}

pub(crate) fn draw_room(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    put(frame, content.x, content.y, &t!("gui.srv.title"), dim());

    let servers = gui.config.servers.clone();
    let default = gui.config.default_server.clone();
    let star = super::star_glyph();
    let marker = super::forward_glyph();

    let name_w = content.width.saturating_sub(30) as usize;
    let branch = if legacy_conhost() { "+" } else { "└" };
    let order = order(gui);
    // The rows that fit under the title, over the gap and the actions line.
    // The window follows the cursor when a key moved it, or when it was in
    // view and its server went elsewhere in the list; else the wheel.
    let total = order.len() + 1; // the add row closes the list
    let fit = (content.height.saturating_sub(5) as usize).max(1);
    let (was, cursor) = (gui.servers.cursor, lit_row(gui));
    let went = cursor != was && (gui.servers.scroll..gui.servers.scroll + fit).contains(&was);
    light(gui, cursor);
    if std::mem::take(&mut gui.servers.reveal) || went {
        gui.servers.scroll = gui.servers.scroll.clamp((cursor + 1).saturating_sub(fit), cursor);
    }
    gui.servers.scroll = gui.servers.scroll.min(total.saturating_sub(fit));
    let scroll = gui.servers.scroll;
    let shown = total.saturating_sub(scroll).min(fit);
    for (pos, &i) in order.iter().enumerate().skip(scroll).take(fit) {
        let entry = &servers[i];
        let y = content.y + 2 + (pos - scroll) as u16;
        let row = Rect { x: content.x, y, width: content.width, height: 1 };
        let selected = gui.servers.cursor == pos;
        let hover = gui.ui.hovers(row);
        if selected {
            frame.render_widget(ratatui::widgets::Block::default().style(sel()), row);
        }
        let current =
            gui.app.connected && config::same_server(&gui.app.session.server_id, &entry.url);
        let parked = entry.peer.as_ref().is_some_and(|p| p.hidden);
        let style = match (selected, current, hover) {
            (true, _, _) => sel().add_modifier(Modifier::BOLD),
            (false, true, _) => Style::default().fg(th().accent).add_modifier(Modifier::BOLD),
            (false, false, true) => bright_bold(),
            // A parked peer reads as parked, not gone (contract clause 24).
            (false, false, false) if parked => dim(),
            (false, false, false) => Style::default(),
        };
        if current {
            let mstyle = if selected { sel() } else { Style::default().fg(th().accent) };
            put(frame, content.x, y, marker, mstyle.add_modifier(Modifier::BOLD));
        }
        let meta = if selected { sel() } else { dim() };
        match &entry.peer {
            // A peer is a branch off its parent's row, named through it —
            // or through the server that stopped sharing it (clause 25).
            Some(peer) => {
                let name = format!("{branch} {}", peer.name);
                put(frame, content.x + 2, y, &super::bar::clip(&name, name_w), style);
                let via = if peer.missing {
                    t!("gui.srv.no_longer_shared", parent = parent_label(gui, &peer.parent)).to_string()
                } else if peer_is_direct(gui, &entry.url) {
                    // Reached over a tunnel of its own (contract clause 27);
                    // the mark first, so the clip never hides it.
                    format!(
                        "{} · {}",
                        t!("gui.srv.direct"),
                        t!("gui.srv.via", parent = parent_label(gui, &peer.parent))
                    )
                } else {
                    t!("gui.srv.via", parent = parent_label(gui, &peer.parent)).to_string()
                };
                put(frame, content.right().saturating_sub(26), y, &super::bar::clip(&via, 23), meta);
            }
            None => {
                let name = config::display_name(entry);
                put(frame, content.x + 2, y, &super::bar::clip(&name, name_w), style);
                let user = entry.username.as_deref().unwrap_or("");
                put(frame, content.right().saturating_sub(26), y, &super::bar::clip(user, 12), meta);
                let version = gui.servers.version_label(&entry.url);
                put(frame, content.right().saturating_sub(12), y, &super::bar::clip(&version, 9), meta);
            }
        }
        if default.as_deref().is_some_and(|d| config::same_server(d, &entry.url)) {
            let dstyle = if selected { sel() } else { Style::default().fg(th().gold) };
            put(frame, content.right().saturating_sub(2), y, star, dstyle);
        }
        gui.ui.click(row, Act::SrvRow(pos));
    }

    // The add row closes the list, cursor-reachable like any other.
    let add_pos = order.len();
    let add_label = format!("+ {}", t!("gui.srv.add"));
    if add_pos >= scroll && add_pos < scroll + fit {
        let add_y = content.y + 2 + (add_pos - scroll) as u16;
        let row = Rect { x: content.x, y: add_y, width: content.width, height: 1 };
        let selected = gui.servers.cursor == servers.len();
        let hover = gui.ui.hovers(row);
        if selected {
            frame.render_widget(ratatui::widgets::Block::default().style(sel()), row);
        }
        let style = if selected {
            sel().add_modifier(Modifier::BOLD)
        } else if hover {
            bright_bold()
        } else {
            dim()
        };
        put(frame, content.x + 2, add_y, &add_label, style);
        gui.ui.click(row, Act::SrvAdd);
    }

    // The cursored row's actions, on their own line under the list.
    let Some(index) = order.get(gui.servers.cursor).copied() else { return };
    let Some(entry) = servers.get(index) else { return };
    let actions_y = (content.y + 2 + shown as u16 + 1).min(content.bottom().saturating_sub(1));
    let tunnel = crate::quickconnect::is_tunnel_id(&entry.url);
    let current = gui.app.connected && config::same_server(&gui.app.session.server_id, &entry.url);
    let is_default = default.as_deref().is_some_and(|d| config::same_server(d, &entry.url));
    let bundled = is_bundled(gui, &entry.url);
    let peer = entry.peer.clone();
    let selectable = config::selectable(entry);
    let id = || entry.url.clone();

    let mut x = content.x + 2;
    let word = |frame: &mut Frame,
                    gui: &mut Gui,
                    x: &mut u16,
                    label: String,
                    style: Style,
                    hover_style: Style,
                    act: Option<Act>| {
        let width = crate::kit::width(&label) as u16;
        let rect = Rect { x: *x, y: actions_y, width, height: 1 };
        let hovered = act.is_some() && gui.ui.hovers(rect);
        put(frame, *x, actions_y, &label, if hovered { hover_style } else { style });
        if let Some(act) = act {
            gui.ui.click(rect, act);
        }
        *x += width + 3;
    };

    if current {
        word(
            frame,
            gui,
            &mut x,
            t!("gui.srv.connected").to_string(),
            Style::default().fg(th().accent),
            Style::default().fg(th().accent),
            None,
        );
    } else if selectable {
        word(
            frame,
            gui,
            &mut x,
            t!("gui.srv.act_switch").to_string(),
            Style::default().fg(th().accent).add_modifier(Modifier::BOLD),
            bright_bold(),
            Some(Act::SrvSwitch(id())),
        );
    }
    // A peer has nothing to edit and no removal while listed: hide or
    // show it, and Forget once its parent stopped listing it (clause 25).
    if let Some(peer) = peer {
        if !is_default && selectable {
            word(
                frame,
                gui,
                &mut x,
                t!("gui.srv.act_default").to_string(),
                dim(),
                bright_bold(),
                Some(Act::SrvDefault(id())),
            );
        }
        if peer.missing {
            word(
                frame,
                gui,
                &mut x,
                t!("gui.srv.act_forget").to_string(),
                Style::default().fg(th().danger),
                Style::default().fg(th().danger).add_modifier(Modifier::BOLD),
                Some(Act::SrvRemove(id())),
            );
        } else if peer.hidden {
            word(
                frame,
                gui,
                &mut x,
                t!("gui.srv.act_show").to_string(),
                dim(),
                bright_bold(),
                Some(Act::SrvShow(id())),
            );
        } else {
            word(
                frame,
                gui,
                &mut x,
                t!("gui.srv.act_hide").to_string(),
                dim(),
                bright_bold(),
                Some(Act::SrvHide(id())),
            );
        }
        return;
    }
    if !tunnel {
        word(
            frame,
            gui,
            &mut x,
            t!("gui.srv.act_edit").to_string(),
            dim(),
            bright_bold(),
            Some(Act::SrvEdit(id())),
        );
    }
    if !is_default {
        word(
            frame,
            gui,
            &mut x,
            t!("gui.srv.act_default").to_string(),
            dim(),
            bright_bold(),
            Some(Act::SrvDefault(id())),
        );
    }
    if tunnel {
        word(
            frame,
            gui,
            &mut x,
            t!("gui.srv.act_qr").to_string(),
            dim(),
            bright_bold(),
            Some(Act::SrvQr(id())),
        );
    }
    if bundled {
        // No Remove: the mark says why, and its dwell tooltip says the rest
        // (contract clause 52).
        let label = t!("gui.srv.bundled").to_string();
        let rect = Rect { x, y: actions_y, width: crate::kit::width(&label) as u16, height: 1 };
        put(frame, x, actions_y, &label, dim());
        gui.ui.tip(rect, t!("gui.srv.bundled_note").to_string());
        return;
    }
    word(
        frame,
        gui,
        &mut x,
        t!("gui.srv.act_remove").to_string(),
        Style::default().fg(th().danger),
        Style::default().fg(th().danger).add_modifier(Modifier::BOLD),
        Some(Act::SrvRemove(id())),
    );
}

/// The add/edit form, the remove confirmation and the pairing QR — one of
/// them at a time, over everything.
pub(crate) fn draw_modals(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    if gui.servers.form.is_some() {
        draw_form(frame, gui, area);
    } else if let Some(url) = gui.servers.confirm.clone() {
        draw_confirm(frame, gui, area, &url);
    } else if gui.servers.qr.is_some() {
        draw_qr(frame, gui, area);
    }
}

/// What one frame of the form needs to know — cloned out so drawing can
/// register clicks on `gui` freely.
struct FormView {
    server: String,
    username: String,
    password: String,
    self_signed: bool,
    public: bool,
    focus: usize,
    editing: bool,
    submitting: bool,
    error: Option<String>,
    signs_in: bool,
    locked_url: bool,
}

fn draw_form(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    match gui.servers.form.as_ref().map(|f| f.stage) {
        Some(FormStage::Choosing) => draw_choose(frame, gui, area),
        Some(FormStage::QuickConnect) => draw_quick_connect(frame, gui, area),
        Some(FormStage::Direct) => draw_direct(frame, gui, area),
        None => {}
    }
}

/// What stands in the way, on the rows above the form's buttons at `floor`:
/// the gold's "! " before it, in three rows at most.
fn draw_error(frame: &mut Frame, inner: Rect, y: u16, floor: u16, words: &str) {
    const ROWS: usize = 3;
    let room = (inner.width as usize).saturating_sub(6);
    let mut rows = super::keep::wrap_keeping(words, room, &[]);
    if rows.len() > ROWS {
        let last = rows.split_off(ROWS - 1).join(" ");
        rows.push(super::bar::clip(&last, room).into_owned());
    }
    let y = y.min(floor.saturating_sub(rows.len() as u16));
    for (row, y) in crate::kit::hung(rows).iter().zip(y..) {
        put(frame, inner.x + 2, y, row, Style::default().fg(th().gold));
    }
}

/// The chooser: the two ways in. The focused way is the primary button; ↑↓
/// or Tab flips.
fn draw_choose(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    gui.ui.click(area, Act::Guard);
    let inner = modal_frame_on(frame, &mut gui.ui, area, 60, 12, th().accent);
    put(frame, inner.x + 1, inner.y, &t!("gui.srv.form_add"), bright_bold());
    modal_close(frame, &mut gui.ui, inner, Act::FormCancel);

    let focus = gui.servers.form.as_ref().map_or(0, |f| f.focus.min(1));
    for (i, (label, desc)) in [
        (t!("gui.srv.method_direct").to_string(), t!("gui.srv.method_direct_desc").to_string()),
        (t!("gui.srv.method_qc").to_string(), t!("gui.srv.method_qc_desc").to_string()),
    ]
    .into_iter()
    .enumerate()
    {
        let at = Rect { x: inner.x + 1, y: inner.y + 2 + 4 * i as u16, width: 26, height: 3 };
        let rect = if focus == i {
            tall_button(frame, &mut gui.ui, at, &label, true, Act::FormMethod(i))
        } else {
            tall_secondary(frame, &mut gui.ui, at, &label, Act::FormMethod(i))
        };
        put(
            frame,
            rect.right() + 2,
            at.y + 1,
            &super::bar::clip(&desc, inner.right().saturating_sub(rect.right() + 3) as usize),
            dim(),
        );
    }
}

/// Quick Connect: servers found on this network — mDNS rows, reachable
/// directly, so a click carries them to the standard page — and the
/// pairing code paste for everywhere else.
fn draw_quick_connect(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    gui.ui.click(area, Act::Guard);
    let inner = modal_frame_on(frame, &mut gui.ui, area, 60, 20, th().accent);
    put(frame, inner.x + 1, inner.y, &t!("gui.srv.form_qc"), bright_bold());
    modal_close(frame, &mut gui.ui, inner, Act::FormCancel);

    let (found, row, scroll, searching, code, submitting, error) = {
        let Some(form) = gui.servers.form.as_mut() else { return };
        // The list follows the cursor that a key moved, and the wheel. On
        // the code's row below them, it shows the last of them.
        if std::mem::take(&mut form.reveal) {
            form.scroll = form.scroll.clamp((form.row + 1).saturating_sub(FOUND_ROWS), form.row);
        }
        form.scroll = form.scroll.min(form.found.len().saturating_sub(FOUND_ROWS));
        (
            form.found.clone(),
            form.row,
            form.scroll,
            form.searching,
            form.code.clone(),
            form.submitting,
            form.error.clone(),
        )
    };

    put(frame, inner.x + 1, inner.y + 2, &t!("gui.srv.on_network"), dim());
    let list_y = inner.y + 3;
    if searching {
        put(frame, inner.x + 2, list_y, &t!("gui.srv.searching"), accent());
    } else if found.is_empty() {
        put(frame, inner.x + 2, list_y, &t!("gui.srv.none_found"), dim());
    }
    for (i, server) in found.iter().enumerate().skip(scroll).take(FOUND_ROWS) {
        let y = list_y + (i - scroll) as u16;
        let rect = Rect { x: inner.x + 1, y, width: inner.width.saturating_sub(2), height: 1 };
        let selected = row == i && !submitting;
        let hover = !submitting && gui.ui.hovers(rect);
        if selected {
            frame.render_widget(ratatui::widgets::Block::default().style(sel()), rect);
        }
        let style = match (selected, hover) {
            (true, _) => sel().add_modifier(Modifier::BOLD),
            (false, true) => bright_bold(),
            (false, false) => Style::default(),
        };
        let label = format!("{} — {}", server.name, server.base_url);
        put(frame, rect.x + 1, y, &super::bar::clip(&label, rect.width as usize - 12), style);
        if let Some(version) = &server.version {
            let words = format!("v{version}");
            let shown = super::bar::clip(&words, 9);
            let vstyle = if selected { sel() } else { dim() };
            put(frame, rect.right().saturating_sub(1 + crate::kit::width(&shown) as u16), y, &shown, vstyle);
        }
        if !submitting {
            gui.ui.click(rect, Act::FormPick(i));
        }
    }

    // The paste card: focused whenever the cursor sits on the paste row,
    // which is where typing anywhere puts it. While the code is on its way no
    // row and no field of the page is held or lights: none takes a press.
    let card_y = list_y + 5;
    let on_paste = row >= found.len();
    let rect = Rect { x: inner.x + 1, y: card_y, width: inner.width.saturating_sub(2), height: 3 };
    let hover = !submitting && gui.ui.hovers(rect);
    let border = if on_paste && !submitting {
        Style::default().fg(th().accent)
    } else if hover {
        Style::default().fg(th().bright)
    } else {
        dim()
    };
    let block = ratatui::widgets::Block::default()
        .borders(ratatui::widgets::Borders::ALL)
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(border)
        .title(ratatui::text::Span::styled(t!("gui.srv.form_code").to_string(), dim()));
    let body = block.inner(rect);
    frame.render_widget(block, rect);
    // The letters are the code's from any row, and so is a paste: the window
    // hands one only to a field that has said where its caret is, and starts
    // an input method there, whose words show here as they are composed.
    if !submitting && (on_paste || !gui.ui.composition().is_empty()) {
        let cursor = code.chars().count();
        super::text_field(frame, &mut gui.ui, body.x + 1, body.y, &code, cursor, body.width.saturating_sub(2), Style::default());
    } else {
        let shown = super::bar::clip(&code, body.width as usize - 2);
        put(frame, body.x + 1, body.y, &shown, dim());
        if !submitting {
            gui.ui.note_caret(Position { x: body.x + 1 + crate::kit::width(&shown) as u16, y: body.y });
        }
    }
    if !submitting {
        gui.ui.click(rect, Act::FormFocus(found.len()));
    }

    let status_y = card_y + 4;
    let buttons_y = inner.bottom().saturating_sub(3);
    if submitting {
        put(
            frame,
            inner.x + 2,
            status_y,
            &super::bar::clip(&t!("gui.srv.dialling"), inner.width as usize - 4),
            accent(),
        );
    } else if let Some(error) = &error {
        draw_error(frame, inner, status_y, buttons_y, error);
    }

    let at = Rect { x: inner.x + 1, y: buttons_y, width: inner.width - 1, height: 3 };
    let connect =
        tall_button(frame, &mut gui.ui, at, &t!("gui.srv.connect"), !submitting, Act::FormSubmit);
    let beside = Rect {
        x: connect.right() + 2,
        y: buttons_y,
        width: inner.right().saturating_sub(connect.right() + 2),
        height: 3,
    };
    let (words, act) = quiet_button(!submitting);
    tall_secondary(frame, &mut gui.ui, beside, &words, act);
}

/// The button beside a form's own: Back where there is a page to go back to,
/// else Cancel, which is all that works while an answer is waited for.
fn quiet_button(back: bool) -> (String, Act) {
    if back {
        (t!("gui.srv.back").to_string(), Act::FormBack)
    } else {
        (t!("gui.srv.cancel").to_string(), Act::FormCancel)
    }
}

fn draw_direct(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    gui.ui.click(area, Act::Guard);
    let inner = modal_frame_on(frame, &mut gui.ui, area, 60, 20, th().accent);
    let view = {
        let Some(form) = gui.servers.form.as_ref() else { return };
        // The server a sign-in is for is called what the list calls it.
        let named = |account: &String| gui.app.server_name_of(account);
        FormView {
            server: form.account.as_ref().map_or_else(|| form.server.clone(), named),
            username: form.username.clone(),
            password: form.password.clone(),
            self_signed: form.self_signed,
            public: form.public,
            focus: form.focus,
            editing: form.editing.is_some(),
            submitting: form.submitting,
            error: form.error.clone(),
            signs_in: form.signs_in(),
            locked_url: form.locked_url,
        }
    };

    let title = if view.signs_in {
        t!("gui.srv.form_signin").to_string()
    } else if view.editing {
        t!("gui.srv.form_edit").to_string()
    } else {
        t!("gui.srv.form_add").to_string()
    };
    put(frame, inner.x + 1, inner.y, &title, bright_bold());
    modal_close(frame, &mut gui.ui, inner, Act::FormCancel);

    let (check_on, check_off) = super::check_glyphs();
    let field_w = inner.width.saturating_sub(2);

    let card = |frame: &mut Frame,
                    gui: &mut Gui,
                    y: u16,
                    label: String,
                    value: &str,
                    focused: bool,
                    enabled: bool,
                    mask: bool,
                    act: Act| {
        let rect = Rect { x: inner.x + 1, y, width: field_w, height: 3 };
        // On its way the form takes no letter and no press: no field of it is
        // held, for the input method either, and none lights.
        let enabled = enabled && !view.submitting;
        let hover = enabled && gui.ui.hovers(rect);
        let border = if focused && enabled {
            Style::default().fg(th().accent)
        } else if hover {
            Style::default().fg(th().bright)
        } else {
            dim()
        };
        let block = ratatui::widgets::Block::default()
            .borders(ratatui::widgets::Borders::ALL)
            .border_type(ratatui::widgets::BorderType::Rounded)
            .border_style(border)
            .title(ratatui::text::Span::styled(label, dim()));
        let body = block.inner(rect);
        frame.render_widget(block, rect);
        let shown: String =
            if mask { value.chars().map(|_| MASK).collect() } else { value.to_string() };
        let text_style = if enabled { Style::default() } else { dim() };
        if focused && enabled {
            let cursor = shown.chars().count();
            let (x, w) = (body.x + 1, body.width.saturating_sub(2));
            if mask {
                // A composition (the window's input method) is masked too.
                let ui = &mut gui.ui;
                super::masked_field(frame, ui, x, body.y, &shown, cursor, w, text_style, MASK);
            } else {
                super::text_field(frame, &mut gui.ui, x, body.y, &shown, cursor, w, text_style);
            }
        } else {
            put(
                frame,
                body.x + 1,
                body.y,
                &super::bar::clip(&shown, body.width as usize - 2),
                text_style,
            );
        }
        if enabled {
            gui.ui.click(rect, act);
        }
    };

    card(
        frame,
        gui,
        inner.y + 1,
        t!("gui.srv.form_server").to_string(),
        &view.server,
        view.focus == 0,
        !view.signs_in && !view.locked_url,
        false,
        Act::FormFocus(0),
    );
    card(
        frame,
        gui,
        inner.y + 4,
        t!("gui.srv.form_username").to_string(),
        &view.username,
        view.focus == 1,
        !view.public,
        false,
        Act::FormFocus(1),
    );
    card(
        frame,
        gui,
        inner.y + 7,
        t!("gui.srv.form_password").to_string(),
        &view.password,
        view.focus == 2,
        !view.public,
        true,
        Act::FormFocus(2),
    );

    for (slot, (on, label)) in [
        (view.self_signed, t!("gui.srv.self_signed").to_string()),
        (view.public, t!("gui.srv.public").to_string()),
    ]
    .into_iter()
    .enumerate()
    {
        let y = inner.y + 10 + slot as u16;
        let text = format!("{} {}", if on { check_on } else { check_off }, label);
        let rect = Rect { x: inner.x + 2, y, width: crate::kit::width(&text) as u16, height: 1 };
        let focused = view.focus == slot + 3 && !view.submitting;
        let hover = !view.submitting && gui.ui.hovers(rect);
        let style = if focused {
            sel().add_modifier(Modifier::BOLD)
        } else if hover {
            bright_bold()
        } else if on {
            Style::default().fg(th().ok)
        } else {
            dim()
        };
        put(frame, rect.x, y, &text, style);
        if !view.submitting {
            gui.ui.click(rect, Act::FormToggle(slot + 3));
        }
    }

    let status_y = inner.y + 13;
    let buttons_y = inner.y + 15;
    if view.submitting {
        put(
            frame,
            inner.x + 2,
            status_y,
            &super::bar::clip(
                &t!("gui.srv.reaching", server = view.server.clone()),
                field_w as usize - 2,
            ),
            accent(),
        );
    } else if let Some(error) = &view.error {
        draw_error(frame, inner, status_y, buttons_y, error);
    }

    let submit_label = if view.signs_in || !view.editing {
        t!("gui.srv.connect").to_string()
    } else {
        t!("gui.srv.save").to_string()
    };
    let at = Rect { x: inner.x + 1, y: buttons_y, width: inner.width - 1, height: 3 };
    let submit_rect =
        tall_button(frame, &mut gui.ui, at, &submit_label, !view.submitting, Act::FormSubmit);
    let beside = Rect {
        x: submit_rect.right() + 2,
        y: buttons_y,
        width: inner.right().saturating_sub(submit_rect.right() + 2),
        height: 3,
    };
    // An add came through the chooser and can go back to it; an edit or a
    // sign-in arrived here directly, so its neutral exit is cancel.
    let (words, act) = quiet_button(!(view.signs_in || view.editing || view.submitting));
    tall_secondary(frame, &mut gui.ui, beside, &words, act);
}

/// The gate before a server goes: a gold frame and no cross, the safe answer
/// first and lit, the other red under the pointer alone (the kit's law). A
/// peer that its server shares no longer is forgotten, which is the word of
/// its row, and not removed.
fn draw_confirm(frame: &mut Frame, gui: &mut Gui, area: Rect, url: &str) {
    gui.ui.click(area, Act::Guard);
    let Some(entry) = gui.config.servers.iter().find(|e| config::same_server(&e.url, url)) else {
        gui.servers.confirm = None;
        return;
    };
    let shown = config::display_name(entry);
    let tunnel = crate::quickconnect::is_tunnel_id(url);
    let (title, yes) = match entry.peer {
        Some(_) => (t!("gui.srv.forget_title"), t!("gui.srv.forget_yes")),
        None => (t!("gui.srv.remove_title"), t!("gui.srv.remove_yes")),
    };
    let inner = modal_frame_on(frame, &mut gui.ui, area, 56, if tunnel { 11 } else { 9 }, th().gold);
    put(frame, inner.x + 1, inner.y, &title, Style::default().fg(th().gold).add_modifier(Modifier::BOLD));

    put(
        frame,
        inner.x + 2,
        inner.y + 2,
        &super::bar::clip(
            &t!("gui.srv.remove_body", server = shown),
            inner.width as usize - 4,
        ),
        Style::default(),
    );
    let buttons_y = inner.bottom().saturating_sub(3);
    if tunnel {
        draw_error(frame, inner, inner.y + 3, buttons_y, &t!("gui.srv.remove_tunnel_note"));
    }

    let at = Rect { x: inner.x + 1, y: buttons_y, width: inner.width - 1, height: 3 };
    let keep = tall_button(frame, &mut gui.ui, at, &t!("gui.srv.remove_keep"), true, Act::SrvConfirm(false));
    let beside = Rect {
        x: keep.right() + 2,
        y: buttons_y,
        width: inner.right().saturating_sub(keep.right() + 2),
        height: 3,
    };
    let tone = |hovered: bool| if hovered { (th().danger, true) } else { (th().dim, false) };
    tall_frame(frame, &mut gui.ui, beside, &yes, 2, tone, Some(Act::SrvConfirm(true)));
}

fn draw_qr(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    gui.ui.click(area, Act::QrClose);
    let (label, code, line_count) = {
        let Some(qr) = gui.servers.qr.as_ref() else { return };
        (qr.label.clone(), qr.code.clone(), qr.lines.len() as u16)
    };
    let height = area.height.saturating_sub(2).min(line_count.max(16) + 6);
    let width = (line_count.max(24) + 8).clamp(40, area.width.saturating_sub(4));
    let inner = modal_frame_on(frame, &mut gui.ui, area, width, height, th().accent);
    put(frame, inner.x + 1, inner.y, &t!("gui.srv.qr_title"), bright_bold());
    modal_close(frame, &mut gui.ui, inner, Act::QrClose);
    put(
        frame,
        inner.x + 1,
        inner.y + 1,
        &super::bar::clip(&label, inner.width as usize - 2),
        dim(),
    );

    let band = Rect {
        x: inner.x + 1,
        y: inner.y + 3,
        width: inner.width.saturating_sub(2),
        height: inner.height.saturating_sub(6),
    };
    // Pixels where the terminal draws them (the probe already answered);
    // half-blocks where it doesn't — and when even those don't fit, the
    // code itself is on screen below to copy by hand.
    let drew = {
        let art = gui.servers.qr.as_ref().and_then(|qr| qr.art.as_ref());
        match art {
            Some(art) => gui.app.graphics.draw(frame, band, art),
            None => false,
        }
    };
    if !drew {
        let Some(qr) = gui.servers.qr.as_ref() else { return };
        if line_count <= band.height && line_count > 0 {
            let x = band.x + (band.width.saturating_sub(line_count)) / 2;
            for (i, line) in qr.lines.iter().enumerate() {
                put(frame, x, band.y + i as u16, line, Style::default());
            }
        } else {
            put(
                frame,
                band.x + 1,
                band.y + 1,
                &super::bar::clip(&t!("gui.srv.qr_enlarge"), band.width as usize - 2),
                dim(),
            );
        }
    }

    put(
        frame,
        inner.x + 1,
        inner.bottom().saturating_sub(2),
        &super::bar::clip(&t!("gui.srv.qr_note"), inner.width as usize - 2),
        dim(),
    );
    put(
        frame,
        inner.x + 1,
        inner.bottom().saturating_sub(1),
        &super::bar::clip(&code, inner.width as usize - 2),
        dim(),
    );
}

// ── Tests ───────────────────────────────────────────────────────────────────

/// The wheel in the room: the window moves; the cursor stays put until a
/// key moves it, which brings it back into view.
pub(crate) fn wheel(gui: &mut Gui, delta: i32) {
    let last = gui.config.servers.len() as i64; // the add row
    gui.servers.scroll = (gui.servers.scroll as i64 + i64::from(delta)).clamp(0, last) as usize;
}

/// The wheel over the Quick Connect page turns the servers found, where they
/// are more than it shows. Whether that page is up.
pub(crate) fn wheel_found(gui: &mut Gui, delta: i32) -> bool {
    let Some(form) = gui.servers.form.as_mut().filter(|form| form.stage == FormStage::QuickConnect) else {
        return false;
    };
    let last = form.found.len().saturating_sub(FOUND_ROWS) as i64;
    form.scroll = (form.scroll as i64 + i64::from(delta)).clamp(0, last) as usize;
    true
}

/// The wheel over the open header dropdown.
pub(crate) fn wheel_dropdown(gui: &mut Gui, delta: i32) {
    let last = gui.config.servers.len() as i64;
    gui.servers.drop_scroll = (gui.servers.drop_scroll as i64 + i64::from(delta)).clamp(0, last) as usize;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ServerEntry, testing::Scratch};
    use crate::tui::app::App;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    /// English words under assertion: the locale lock, and English pinned —
    /// the locale is process-wide, and the tests that switch it hold the
    /// lock while they draw in another language.
    fn english() -> std::sync::RwLockReadGuard<'static, ()> {
        let guard = crate::setup::tests::LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        rust_i18n::set_locale("en");
        guard
    }

    fn entry(url: &str, username: Option<&str>) -> ServerEntry {
        ServerEntry {
            url: url.to_string(),
            username: username.map(str::to_string),
            ..ServerEntry::default()
        }
    }

    /// A Gui holding two saved servers, connected to the first.
    fn two_server_gui() -> Gui {
        let mut config = Config::default();
        config.servers = vec![
            entry("http://attic.local:3000", Some("paul")),
            entry("http://office.local:3000", None),
        ];
        let mut gui = Gui::new(
            config,
            false,
            App::new(Some("http://attic.local:3000".into()), None, None),
        );
        gui.app.connected = true;
        gui
    }

    /// `count` servers found on this network: srv1, srv2 and on.
    fn found(count: usize) -> Vec<crate::discovery::DiscoveredServer> {
        let server = |i: usize| crate::discovery::DiscoveredServer {
            name: format!("srv{i}"),
            base_url: format!("http://10.0.0.{i}:3000"),
            version: None,
            quick_connect: false,
        };
        (1..=count).map(server).collect()
    }

    fn draw(gui: &mut Gui) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| super::super::render(frame, gui)).unwrap();
        let buffer = terminal.backend().buffer();
        let area = *buffer.area();
        (0..area.height)
            .map(|y| (0..area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    /// Yes to the question before a removal, by its key: that counts at once,
    /// where a press so soon would be the second half of a double click.
    fn answer_yes(gui: &mut Gui) {
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        handle_key(gui, KeyEvent::from(KeyCode::Char('y')));
    }

    #[test]
    fn the_header_grows_a_dropdown_once_a_second_server_is_saved() {
        let _en = english();
        // The chevron obeys the same glyph gate as everything else, so the
        // assertion reads it from the same switch.
        let chevron = if legacy_conhost() { " v" } else { " ▾" };
        let mut gui = two_server_gui();
        gui.queue_open = false;
        let rows = draw(&mut gui);
        assert!(rows[0].contains("[+]"), "the add button is always there");
        assert!(
            rows[0].contains(&format!("attic.local:3000{chevron}")),
            "two servers make the label a menu: {}",
            rows[0]
        );

        gui.act(Act::SrvMenu);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("office.local"), "the other server is a row");
        assert!(all.contains(&format!("+ {}", t!("gui.srv.add"))), "so is adding one");

        // One server only: no chevron, no menu.
        let mut config = Config::default();
        config.servers = vec![entry("http://attic.local:3000", None)];
        let mut lone =
            Gui::new(config, false, App::new(Some("http://attic.local:3000".into()), None, None));
        lone.app.connected = true;
        let rows = draw(&mut lone);
        assert!(!rows[0].contains(&format!("attic.local:3000{chevron}")));
    }

    /// The menu's view lists the rows its cells draw, in their order, the
    /// session's server current, the default one marked, the add row's
    /// words and the wheel's scroll; none while it is closed.
    #[test]
    fn the_menus_view_lists_the_rows_its_cells_draw() {
        let _en = english();
        let mut gui = two_server_gui();
        gui.config.default_server = Some("http://office.local:3000".into());
        assert_eq!(menu_view(&gui), None, "closed");
        gui.act(Act::SrvMenu);
        let view = menu_view(&gui).expect("open");
        let rows = draw(&mut gui);
        let names: Vec<&str> = view.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        // The frame from row 1, its rows inside it.
        for (row, shown) in view.rows.iter().zip(2..) {
            assert!(rows[shown].contains(&row.name), "{:?} on its row:\n{}", row.name, rows.join("\n"));
            let at = rows[shown].find(&row.name).unwrap();
            let x = rows[shown][..at].chars().count() as u16;
            assert_eq!(gui.ui.hit(ratatui::layout::Position { x, y: shown as u16 }), Some(Act::SrvSwitch(row.id.clone())));
            assert!(row.peer.is_none());
        }
        assert!(view.rows[0].current && !view.rows[1].current, "the session's server");
        assert!(!view.rows[0].default && view.rows[1].default, "the default one");
        assert_eq!(view.add, t!("gui.srv.add"));
        assert!(rows[4].contains(&format!("+ {}", view.add)), "the add row last:\n{}", rows.join("\n"));
        assert_eq!(view.scroll, 0);
    }

    #[test]
    fn picking_a_dropdown_row_switches_through_the_apps_funnel() {
        let scratch = Scratch::new("gui-switch");
        let _ = &scratch; // credentials load finds an empty dir, not the user's
        let mut gui = two_server_gui();
        // On disk too: the switch saves the outgoing session and reloads.
        config::save(&gui.config).unwrap();
        gui.app.push_queue(crate::api::types::Track {
            filepath: "music/a.mp3".into(),
            metadata: Default::default(),
        });
        gui.app.now_playing = Some(crate::api::types::Track {
            filepath: "music/a.mp3".into(),
            metadata: Default::default(),
        });

        switch_to(&mut gui, 1);
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::Connect { server, .. }) if server == "http://office.local:3000"
            )),
            "the switch rode out as the App's own connect: {:?}",
            gui.pending
        );
        assert_eq!(gui.app.queue.items.len(), 1, "the queue comes along: its rows know their server");
        assert!(gui.app.now_playing.is_some(), "what was streaming keeps playing");
        assert_eq!(gui.app.session.server_id, "http://office.local:3000");
        assert_eq!(gui.servers.switching.as_deref(), Some("http://office.local:3000"));

        // Connected clears the in-flight marker.
        observe(
            &mut gui,
            &Event::Connected {
                server: "http://office.local:3000".into(),
                id: "http://office.local:3000".into(),
                username: None,
                token: None,
                ping: Box::default(),
            },
        );
        assert!(gui.servers.switching.is_none());
    }

    #[test]
    fn an_unreachable_server_keeps_the_picker_says_so_and_leaves_the_transport_live() {
        let _en = english();
        use crate::api::types::Track;
        use crate::tui::app::{KnownServer, Origin, Queued};
        use crate::tui::worker::AudioCmd;
        use ratatui::layout::Position;

        // Two rows from the working server, the first playing. The switch
        // saves the outgoing session and reloads the config, so the two
        // servers are on disk in a scratch dir — not the user's, and not
        // whatever another test's scratch dir holds.
        let scratch = Scratch::new("gui-offline");
        let _ = &scratch;
        let mut gui = two_server_gui();
        config::save(&gui.config).unwrap();
        let attic = "http://attic.local:3000";
        gui.app.servers.push(KnownServer {
            id: attic.into(),
            name: "attic".into(),
            token: None,
            username: None,
            self_signed: false,
            peer: None,
            pairing: None, dj: Default::default(),
        });
        let row = |path: &str| Queued {
            dj: None,
            origin: Origin { server: attic.into(), peer: None },
            track: Track { filepath: path.into(), metadata: Default::default() },
        };
        gui.app.queue.items = vec![row("music/a.mp3"), row("music/b.mp3")];
        gui.app.queue.current = Some(0);
        gui.app.now_playing = Some(row("music/a.mp3").track);

        // The switch goes out, and the server does not answer — the event
        // reaches the shell's observer and the App, as the loop delivers it.
        switch_to(&mut gui, 1);
        assert!(!gui.app.connected);
        deliver(&mut gui, failed("http://office.local:3000", "connection refused"));
        assert!(!gui.app.connecting, "the attempt is over");
        assert!(gui.servers.switching.is_none(), "the switch is over");
        assert!(gui.note.is_none(), "its reaching… note is gone");

        // The header keeps the label and the picker; the room says so.
        let rows = draw(&mut gui);
        let chevron = if crate::kit::theme::legacy_conhost() { " v" } else { " ▾" };
        assert!(
            rows[0].contains("office.local:3000") && rows[0].contains(chevron),
            "the label and the picker stay: {:?}",
            rows[0]
        );
        let label_x =
            rows[0].char_indices().position(|(i, _)| rows[0][i..].starts_with("office.local")).unwrap();
        assert_eq!(gui.ui.hit(Position { x: label_x as u16, y: 0 }), Some(Act::SrvMenu));
        let all = rows.join("\n");
        assert!(
            all.contains("! http://office.local:3000 is offline"),
            "the room names it, after a gold line's \"! \":\n{all}"
        );
        assert!(all.contains("Try again"), "and offers another go:\n{all}");

        // The transport is live: Next plays the queue's row from ITS server.
        gui.pending.clear();
        gui.act(Act::Next);
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Audio(AudioCmd::Play { url, .. }) if url.contains("attic.local")
            )),
            "next plays from the row's own server: {:?}",
            gui.pending
        );

        // Try again asks the same server once more, the switch's way.
        gui.pending.clear();
        gui.act(Act::SrvRetry);
        assert!(gui.pending.iter().any(|e| matches!(
            e,
            Effect::Api(ApiCmd::Connect { server, .. }) if server == "http://office.local:3000"
        )));
        assert_eq!(gui.servers.switching.as_deref(), Some("http://office.local:3000"));
        assert!(gui.note.as_ref().is_some_and(|(text, _)| text.contains("office.local")));
    }

    /// One view for both faces: what a room says while no session is up —
    /// "reaching…"; a named server offline, led by the gold line's "! ",
    /// its hint and Try again; no server and Add a server — is
    /// `disconnected_view`'s, word for word, and every room that says it
    /// draws that view in cells at its own gap under the room's top: the
    /// line in its ink, the hint dim under it, the tall button three rows
    /// down with its press. Guards the two faces wording a dead session
    /// apart, and a face that leads the gold line with nothing.
    #[test]
    fn the_disconnected_words_are_one_view_for_both_faces() {
        let _en = english();
        use super::super::{
            ALBUMS_NAV, ARTISTS_NAV, DISCOVER_NAV, FILES_NAV, GENRES_NAV, LAST_PLAYED_NAV, MOST_PLAYED_NAV,
            PEER_RECS_NAV, PLAYLISTS_NAV, RATED_NAV, RECENT_NAV, SEARCH_NAV, SONIC_NAV, TORRENT_NAV, bar::clip,
        };
        use ratatui::layout::Position;
        let reaching = || {
            let mut gui = two_server_gui();
            gui.app.connected = false;
            gui.app.connecting = true;
            gui
        };
        let offline = || {
            let mut gui = two_server_gui();
            gui.app.connected = false;
            gui
        };
        let alone = || Gui::new(Config::default(), false, App::new(None, None, None));
        assert_eq!(disconnected_view(&reaching()), Disconnected::Reaching);
        let named = Disconnected::Offline {
            line: "! http://attic.local:3000 is offline \u{2014} couldn't connect".into(),
            hint: "Try again, or pick another server.".into(),
        };
        assert_eq!(disconnected_view(&offline()), named);
        let none = "no server saved \u{2014} run mstream-player setup, or: mstream-player gui --server <address>";
        assert_eq!(disconnected_view(&alone()), Disconnected::NoServer { line: none.into() });

        // Each room that says it, and how many rows under the room's top.
        let rooms = [
            (FILES_NAV, 2), (ALBUMS_NAV, 0), (ARTISTS_NAV, 0), (GENRES_NAV, 0), (RECENT_NAV, 0), (RATED_NAV, 0),
            (LAST_PLAYED_NAV, 0), (MOST_PLAYED_NAV, 0), (SEARCH_NAV, 0), (DISCOVER_NAV, 2), (PEER_RECS_NAV, 2),
            (PLAYLISTS_NAV, 2), (SONIC_NAV, 2), (TORRENT_NAV, 2),
        ];
        let states: [fn() -> Gui; 3] = [reaching, offline, alone];
        for make in states {
            for (room, gap) in rooms {
                let mut gui = make();
                gui.active = room;
                let view = disconnected_view(&gui);
                let case = format!("room {room}, {view:?}");
                let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
                terminal.draw(|frame| super::super::render(frame, &mut gui)).unwrap();
                let b = terminal.backend().buffer();
                let content = gui.room_rect();
                let (x, y, width) = (content.x, content.y + gap, usize::from(content.width));
                let row = |y: u16| (x..content.right()).map(|x| b[(x, y)].symbol()).collect::<String>();
                let (line, ink, hint, button) = match view {
                    Disconnected::Reaching => (t!("busy.reaching").to_string(), th().accent, None, None),
                    Disconnected::Offline { line, hint } => {
                        (line, th().gold, Some(hint), Some((t!("gui.srv.retry"), Act::SrvRetry)))
                    }
                    Disconnected::NoServer { line } => (line, th().dim, None, Some((t!("gui.srv.add"), Act::SrvAdd))),
                };
                assert!(row(y).starts_with(&*clip(&line, width)), "{case}: {:?}", row(y));
                assert_eq!(b[(x, y)].fg, ink, "{case}: the line's ink");
                if let Some(hint) = hint {
                    assert!(row(y + 1).starts_with(&*clip(&hint, width)), "{case}: {:?}", row(y + 1));
                    assert_eq!(b[(x, y + 1)].fg, th().dim, "{case}: the hint's ink");
                }
                let label = row(y + 4);
                match button {
                    Some((words, act)) => {
                        let at = label.find(&*words).unwrap_or_else(|| panic!("{case}: the button's words: {label:?}"));
                        let bx = x + label[..at].chars().count() as u16;
                        assert_eq!(gui.ui.hit(Position { x: bx, y: y + 4 }), Some(act), "{case}: the button's press");
                    }
                    None => assert!(label.trim().is_empty(), "{case}: no button while reaching: {label:?}"),
                }
            }
        }
    }

    #[test]
    fn switching_to_the_current_server_is_a_no_op() {
        let mut gui = two_server_gui();
        switch_to(&mut gui, 0);
        assert!(gui.pending.is_empty());
        assert!(gui.servers.switching.is_none());
    }

    #[test]
    fn a_switch_stands_the_stats_page_and_the_admin_rooms_down_until_the_new_server_answers() {
        use super::super::{Screen, admin, stats};
        // A switch that never lands has no Connected to rebuild them by, so
        // the page and the rooms go at the switch: nothing goes on reading,
        // or changing, the server being left while the header names the
        // new one. Unresolvable hosts, so nothing a test opens reaches out.
        let _locale = crate::setup::tests::LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        rust_i18n::set_locale("en");
        let scratch = Scratch::new("gui-switch-screens");
        let _ = &scratch;
        for screen in [Screen::Stats, Screen::Admin] {
            let attic = "http://attic.invalid:3000";
            let config = Config {
                servers: vec![entry(attic, Some("paul")), entry("http://office.invalid:3000", None)],
                ..Config::default()
            };
            config::save(&config).unwrap();
            let mut gui = Gui::new(config, false, App::new(Some(attic.into()), None, None));
            gui.app.connected = true;
            gui.act(Act::Screen(screen));
            let up = |gui: &Gui| match screen {
                Screen::Stats => gui.stats.page.is_some(),
                _ => gui.admin.room.is_some() && gui.admin.log.running(),
            };
            assert!(up(&gui), "{screen:?} opens on the first server");

            switch_to(&mut gui, 1);
            assert!(!up(&gui), "{screen:?} stands down at the switch");
            let why = match screen {
                Screen::Stats => t!("gui.stats.no_session"),
                _ => t!("gui.admin.no_session"),
            };
            let all = draw(&mut gui).join("\n");
            assert!(all.contains(&*why), "{screen:?} says why:\n{all}");

            // The new server answers, and the loop opens it there.
            let connected = Event::Connected {
                server: "http://office.invalid:3000".into(),
                id: "http://office.invalid:3000".into(),
                username: None,
                token: None,
                ping: Box::default(),
            };
            observe(&mut gui, &connected);
            let effects = gui.app.apply_event(connected);
            gui.pend(effects);
            stats::reopen(&mut gui);
            admin::reopen(&mut gui);
            assert!(up(&gui), "{screen:?} opens again on the new server");
        }
    }

    #[test]
    fn the_add_flow_starts_at_the_chooser() {
        let _en = english();
        let mut gui = two_server_gui();
        open_add(&mut gui);
        assert_eq!(gui.servers.form.as_ref().unwrap().stage, FormStage::Choosing);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains(&t!("gui.srv.method_direct").to_string()), "standard is offered");
        assert!(all.contains(&t!("gui.srv.method_qc").to_string()), "and Quick Connect");

        // Enter on the focused method opens its page; Esc from the
        // chooser closes the whole flow.
        submit_form(&mut gui);
        assert_eq!(gui.servers.form.as_ref().unwrap().stage, FormStage::Direct);
        form_back(&mut gui);
        assert_eq!(gui.servers.form.as_ref().unwrap().stage, FormStage::Choosing);
        form_back(&mut gui);
        assert!(gui.servers.form.is_none());
    }

    #[test]
    fn the_book_follows_the_config_so_a_reconciled_peer_has_its_name() {
        // The rig found this: a peer written by the reconcile was in the
        // config but not in the App's book, so the header showed its raw
        // identity instead of its name.
        let mut gui = two_server_gui();
        let parent = gui.config.servers[0].url.clone();
        gui.config.servers.push(config::ServerEntry {
            url: config::peer_identity(&parent, 3),
            username: None,
            last_path: None,
            self_signed: false,
            peer: Some(config::PeerEntry {
                parent: parent.clone(),
                id: 3,
                name: "Nas".into(),
                missing: false,
                hidden: false,
            }),
            dj_sources_off: Vec::new(),
            dj_min_rating: None,
            dj_genre_filter: None,
            dj_genre_mode: None,
            dj_genres: None,
            dj_genre_source: None,
            ytdl_library: None,
            ytdl_layout: None,
            ytdl_layout_kind: None,
            ytdl_format: None,
            extra: Default::default(),
        });
        super::super::refresh_book(&mut gui);
        let book = gui
            .app
            .servers
            .iter()
            .find(|s| s.peer == Some((parent.clone(), 3)))
            .expect("the peer is in the book");
        assert_eq!(book.name, "Nas");
        gui.app.session.server_id = config::peer_identity(&parent, 3);
        gui.app.session.peer = Some((parent.clone(), 3));
        assert!(gui.app.server_display().starts_with("Nas via "), "{}", gui.app.server_display());
    }

    #[test]
    fn the_quick_connect_page_discovers_and_takes_a_code() {
        let mut gui = two_server_gui();
        open_add(&mut gui);
        gui.act(Act::FormMethod(1));
        let form = gui.servers.form.as_ref().unwrap();
        assert_eq!(form.stage, FormStage::QuickConnect);
        assert!(form.searching, "the browse starts with the page");
        assert!(
            gui.pending.iter().any(|e| matches!(e, Effect::Discover)),
            "the mDNS browse rode out: {:?}",
            gui.pending
        );

        // The browse answers: rows land on the page, cursor on the first.
        observe(
            &mut gui,
            &Event::ServersDiscovered(vec![crate::discovery::DiscoveredServer {
                name: "attic".into(),
                base_url: "http://192.168.1.71:3999".into(),
                version: Some("5.13.2".into()),
                quick_connect: true,
            }]),
        );
        let form = gui.servers.form.as_ref().unwrap();
        assert!(!form.searching);
        assert_eq!(form.row, 0, "the cursor lands on the first server");
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("attic"), "discovered servers are rows");
        assert!(all.contains("v5.13.2"), "with their advertised version");

        // Picking a row is not a dial — it carries the address to the
        // standard page, where credentials live.
        gui.act(Act::FormPick(0));
        let form = gui.servers.form.as_ref().unwrap();
        assert_eq!(form.stage, FormStage::Direct);
        assert_eq!(form.server, "http://192.168.1.71:3999");
    }

    /// Ctrl+V typed a "v" where the paste found no field, and any other
    /// letter with Ctrl its own: at the end of a password, unseen. AltGr
    /// comes as Ctrl and Alt, and types.
    #[test]
    fn ctrl_with_a_letter_types_nothing_and_altgr_types() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        let mut gui = two_server_gui();
        open_add(&mut gui);
        gui.act(Act::FormMethod(0));
        gui.act(Act::FormFocus(2));
        for (letter, held) in [('a', KeyModifiers::NONE), ('v', KeyModifiers::CONTROL), ('@', altgr), ('B', KeyModifiers::SHIFT)] {
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(letter), held));
        }
        assert_eq!(gui.servers.form.as_ref().unwrap().password, "a@B");

        gui.act(Act::FormBack);
        gui.act(Act::FormMethod(1));
        gui.servers.form.as_mut().unwrap().found = found(1);
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL));
        let form = gui.servers.form.as_ref().unwrap();
        assert!(form.code.is_empty() && form.row == 0, "nor does it take the cursor to the code");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('m'), altgr));
        let form = gui.servers.form.as_ref().unwrap();
        assert_eq!((form.code.as_str(), form.row), ("m", 1));
    }

    /// The window hands a paste to a field that has said where its caret is,
    /// and with the cursor on a server that was found none had: the code
    /// went nowhere, and Ctrl+V typed its "v" there.
    #[test]
    fn a_paste_goes_to_the_code_from_a_found_servers_row() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        let _en = english();
        let mut gui = two_server_gui();
        open_add(&mut gui);
        draw(&mut gui);
        assert_eq!(gui.ui.caret_at(), None, "the first page has no field");
        gui.act(Act::FormMethod(1));
        gui.servers.form.as_mut().unwrap().found = found(2);
        let caret = |gui: &mut Gui| {
            draw(gui);
            let card = gui.ui.clicks.iter().find(|(_, act)| *act == Act::FormFocus(2)).map(|(rect, _)| *rect);
            let at = gui.ui.caret_at().expect("the code's caret");
            assert!(card.is_some_and(|card| card.contains(at)), "{at:?} in {card:?}");
            at
        };
        let start = caret(&mut gui);
        assert_eq!(gui.servers.form.as_ref().unwrap().row, 0);
        // As the window types what the clipboard has (src/gui/window/input.rs).
        for letter in "mstr1:abc".chars() {
            handle_key(&mut gui, KeyEvent::from(KeyCode::Char(letter)));
        }
        let form = gui.servers.form.as_ref().unwrap();
        assert_eq!((form.code.as_str(), form.row), ("mstr1:abc", 2));
        // Up from there, the next one goes on where this one ends.
        handle_key(&mut gui, KeyEvent::from(KeyCode::Up));
        assert_eq!(gui.servers.form.as_ref().unwrap().row, 1);
        assert_eq!(caret(&mut gui).x, start.x + 9);
        // What an input method composes shows there before it is typed.
        gui.ui.set_composition("xyz");
        assert!(draw(&mut gui).join("\n").contains("mstr1:abcxyz"));
    }

    /// The page has four rows for the servers found, and drew the first four:
    /// the cursor went on to a fifth unseen, and Enter there picked it.
    #[test]
    fn the_servers_found_follow_the_cursor_and_the_wheel() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        let _en = english();
        let mut gui = two_server_gui();
        open_add(&mut gui);
        gui.act(Act::FormMethod(1));
        gui.servers.form.as_mut().unwrap().found = found(6);
        // The servers that the page shows, by the press each takes.
        let shown = |gui: &mut Gui| {
            let page = draw(gui).join("\n");
            let picks: Vec<usize> = gui.ui.clicks.iter().filter_map(|(_, act)| if let Act::FormPick(i) = act { Some(*i) } else { None }).collect();
            assert!(picks.iter().all(|i| page.contains(&format!("srv{} — http://10.0.0.{}:3000", i + 1, i + 1))), "{picks:?}: {page}");
            picks
        };
        let press = |gui: &mut Gui, code: KeyCode| handle_key(gui, KeyEvent::from(code));
        assert_eq!(shown(&mut gui), [0, 1, 2, 3]);
        for _ in 0..4 {
            press(&mut gui, KeyCode::Down);
        }
        assert_eq!(shown(&mut gui), [1, 2, 3, 4], "the fifth is on the page as the cursor is");
        // The wheel turns the list and leaves the cursor.
        let at = Position { x: 50, y: 14 };
        gui.wheel(at, -3);
        assert_eq!(shown(&mut gui), [0, 1, 2, 3]);
        assert_eq!(gui.servers.form.as_ref().unwrap().row, 4);
        // Enter shows the server that is lit, and then takes it.
        press(&mut gui, KeyCode::Enter);
        assert_eq!(gui.servers.form.as_ref().unwrap().stage, FormStage::QuickConnect);
        assert_eq!(shown(&mut gui), [1, 2, 3, 4]);
        gui.wheel(at, 9);
        assert_eq!(shown(&mut gui), [2, 3, 4, 5], "no further than the last");
        press(&mut gui, KeyCode::Enter);
        let form = gui.servers.form.as_ref().unwrap();
        assert_eq!((form.stage, form.server.as_str()), (FormStage::Direct, "http://10.0.0.5:3000"));
    }

    #[test]
    fn a_pasted_code_dials_through_the_funnel_and_seats_on_answer() {
        let scratch = Scratch::new("gui-pasted-code");
        let _ = &scratch;
        let mut gui = two_server_gui();
        open_add(&mut gui);
        gui.act(Act::FormMethod(1));
        // Typing anywhere means "I have a code" — the TUI's rule.
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let code = crate::quickconnect::testing::sample_code();
        let id = crate::quickconnect::testing::sample_id();
        for c in code.chars() {
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert_eq!(gui.servers.form.as_ref().unwrap().code, code, "keys landed in the code");
        submit_form(&mut gui);
        assert_eq!(gui.servers.pending_code.as_deref(), Some(code.as_str()));
        assert_eq!(gui.servers.pending_dial.as_deref(), Some(id.as_str()), "filed under the code's identity");
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::TunnelOpen { id: opened, credential }) if *opened == id && credential.reveal() == code
            )),
            "the dial rode the funnel: {:?}",
            gui.pending
        );
        assert!(gui.app.session.tunnel_code.is_none(), "nothing seated until it answers");

        // The tunnel comes up: the GUI connects through it, under the
        // identity, with the bridge's loopback token on every request.
        gui.pending.clear();
        observe(
            &mut gui,
            &Event::TunnelUp {
                id: id.clone(),
                local_url: "http://127.0.0.1:51234".into(),
                local_token: "lt".into(),
            },
        );
        assert!(
            matches!(
                &code_asks(&gui)[..],
                [ApiCmd::Connect { server, identity, local_token, .. }]
                    if server == "http://127.0.0.1:51234" && *identity == id && local_token.as_deref() == Some("lt")
            ),
            "connected through the fresh tunnel: {:?}",
            gui.pending
        );

        // Another Connected landing meanwhile — a launch dial that finished,
        // the same server's among them — takes nothing: the code is this
        // dial's alone.
        gui.app.push_queue(crate::api::types::Track {
            filepath: "music/a.mp3".into(),
            metadata: Default::default(),
        });
        for other in ["mstream+iroh://someoneelse", id.as_str()] {
            observe(
                &mut gui,
                &Event::Connected {
                    server: "http://127.0.0.1:40000".into(),
                    id: other.into(),
                    username: None,
                    token: None,
                    ping: Box::default(),
                },
            );
            assert!(gui.app.session.tunnel_code.is_none(), "{other}: another's Connected seats nothing");
            assert_eq!(gui.servers.pending_dial.as_deref(), Some(id.as_str()), "{other}: the dial stays pending");
        }

        // The dial is answered: the code is seated for the save, the queue
        // stays (its rows know their server), the form closes.
        let answer = Box::new(Event::Connected {
            server: "http://127.0.0.1:51234".into(),
            id: id.clone(),
            username: None,
            token: None,
            ping: Box::default(),
        });
        assert!(observe(&mut gui, &Event::Dialled { dial: 1, answer }), "the App's to seat");
        assert_eq!(gui.app.session.tunnel_code.as_deref(), Some(code.as_str()));
        assert!(gui.app.tunnel_hold.is_none(), "the dial's hold on its tunnel is let go");
        assert_eq!(gui.app.queue.items.len(), 1, "the queue is kept across the dial");
        assert!(gui.servers.pending_code.is_none());
        assert!(gui.servers.form.is_none());
    }

    #[test]
    fn a_failed_dial_costs_an_error_line_never_the_session() {
        let mut gui = two_server_gui();
        open_add(&mut gui);
        gui.act(Act::FormMethod(1));
        submit_form(&mut gui);
        let form = gui.servers.form.as_ref().unwrap();
        assert!(form.error.is_some(), "an empty code is refused locally");

        // A code that is not one is refused before any dial.
        gui.servers.form.as_mut().unwrap().code = "mstr1:bad".into();
        submit_form(&mut gui);
        let form = gui.servers.form.as_ref().unwrap();
        assert!(form.error.is_some(), "garbage is refused locally");
        assert!(!form.submitting);
        assert!(gui.servers.pending_dial.is_none());

        // A real code whose server does not answer: the failure lands on
        // the form and nowhere else.
        let code = crate::quickconnect::testing::sample_code();
        let id = crate::quickconnect::testing::sample_id();
        gui.servers.form.as_mut().unwrap().code = code;
        submit_form(&mut gui);
        assert!(gui.servers.form.as_ref().unwrap().submitting);
        observe(
            &mut gui,
            &Event::TunnelFailed { id, rejected: false, why: "could not reach the tunnel".into() },
        );
        let form = gui.servers.form.as_ref().unwrap();
        assert!(!form.submitting);
        assert_eq!(form.error.as_deref(), Some("could not reach the tunnel"));
        assert!(gui.servers.pending_code.is_none());
        assert!(gui.servers.pending_dial.is_none());
        assert!(gui.app.session.tunnel_code.is_none(), "the session never felt it");
        assert_eq!(gui.app.session.server_id, "http://attic.local:3000", "still home");

        // Esc while it dials: nothing of it is held on to.
        submit_form(&mut gui);
        assert!(gui.app.tunnel_hold.is_some());
        handle_key(&mut gui, ratatui::crossterm::event::KeyEvent::from(ratatui::crossterm::event::KeyCode::Esc));
        assert!(gui.servers.form.is_none() && gui.servers.pending_dial.is_none() && gui.app.tunnel_hold.is_none());
    }

    #[test]
    fn the_form_validates_before_any_network() {
        let _en = english();
        let mut gui = two_server_gui();
        open_add(&mut gui);
        gui.act(Act::FormMethod(0));
        submit_form(&mut gui);
        let form = gui.servers.form.as_ref().unwrap();
        assert!(form.error.is_some(), "an empty address is refused locally");

        let form = gui.servers.form.as_mut().unwrap();
        form.server = "http://host:3000".into();
        form.username = "alice".into();
        submit_form(&mut gui);
        let form = gui.servers.form.as_ref().unwrap();
        assert!(
            form.error.as_deref().unwrap().contains(&t!("gui.srv.need_password").to_string()),
            "a username without a password is caught here"
        );
    }

    /// A sign-in sent its password over plain http past the local network
    /// without a word, where an Add asked first. And the warning ran off the
    /// form's edge before it said how to send it anyway.
    #[test]
    fn a_password_crosses_the_internet_in_the_clear_only_once_it_is_said() {
        let _en = english();
        let far = "http://music.example.com";
        let sent = |gui: &Gui| gui.pending.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Login { password, .. }) if password.reveal() == "pw"));
        let mut gui = two_server_gui();
        gui.app.connected = false;
        gui.app.session.server = far.into();
        gui.app.session.server_id = far.into();
        deliver(&mut gui, Event::NeedsLogin { server: far.into(), id: far.into(), token: None });
        let form = gui.servers.form.as_mut().expect("its sign-in");
        assert!(form.signs_in());
        (form.username, form.password) = ("alice".into(), "pw".into());
        gui.act(Act::FormSubmit);
        assert!(!sent(&gui) && gui.servers.form.as_ref().is_some_and(|f| !f.submitting && f.password == "pw"));
        let rows = draw(&mut gui);
        let at = rows.iter().position(|row| row.contains("! http://music.example.com is plain http — your")).unwrap_or_else(|| panic!("{}", rows.join("\n")));
        assert!(rows[at + 1].contains("  password would cross the internet unencrypted. Enter"), "{}", rows.join("\n"));
        assert!(rows[at + 2].contains("  again to send it anyway."), "{}", rows.join("\n"));
        // The key is held still, or the click was a double one. Each such
        // press starts the wait anew: held past the end of it, the key would
        // be the yes.
        let later = Instant::now() + READ_FIRST;
        gui.servers.form.as_mut().unwrap().insecure_ack = Some((far.into(), later));
        gui.act(Act::FormSubmit);
        let form = gui.servers.form.as_mut().unwrap();
        assert!(form.password == "pw" && form.error.is_some());
        assert!(form.insecure_ack.as_ref().is_some_and(|(_, last)| *last < later), "it waits from this press on");
        form.insecure_ack = Some((far.into(), Instant::now() - READ_FIRST));
        assert!(!sent(&gui), "{:?}", gui.pending);
        gui.act(Act::FormSubmit);
        assert!(sent(&gui), "{:?}", gui.pending);

        // Tried as a public server first, which it is not: what was typed is
        // there still, the box ticked that is not saved so, and the warning is
        // not said twice.
        let mut gui = two_server_gui();
        gui.config.servers.push(config::ServerEntry { url: far.into(), ..Default::default() });
        gui.app.connected = false;
        gui.app.session.server = far.into();
        gui.app.session.server_id = far.into();
        let asks = || Event::NeedsLogin { server: far.into(), id: far.into(), token: None };
        deliver(&mut gui, asks());
        let form = gui.servers.form.as_mut().unwrap();
        (form.username, form.self_signed, form.public) = ("alice".into(), true, true);
        form.insecure_ack = Some((far.into(), Instant::now() - READ_FIRST));
        gui.act(Act::FormSubmit);
        deliver(&mut gui, asks());
        let form = gui.servers.form.as_mut().unwrap();
        assert!(form.username == "alice" && form.self_signed && !form.public && !form.submitting);
        form.password = "pw".into();
        gui.act(Act::FormSubmit);
        assert!(sent(&gui), "{:?}", gui.pending);

        // One at home is asked nothing, nor one that sends no password.
        for (server, public) in [("http://attic.local:3000", false), (far, true)] {
            let mut gui = two_server_gui();
            gui.app.connected = false;
            gui.app.session.server = server.into();
            gui.app.session.server_id = server.into();
            deliver(&mut gui, Event::NeedsLogin { server: server.into(), id: server.into(), token: None });
            let form = gui.servers.form.as_mut().expect("its sign-in");
            (form.username, form.password, form.public) = ("alice".into(), "pw".into(), public);
            gui.act(Act::FormSubmit);
            assert!(gui.servers.form.as_ref().is_some_and(|f| f.submitting && f.error.is_none()), "{server}, public: {public}");
        }
    }

    /// A longer address took the room of the words behind it, which say how
    /// to send the password anyway.
    #[test]
    fn the_plain_http_warning_is_whole_whatever_the_address() {
        let Some(code) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
        let far = "http://music.the-henderson-home.ap-southeast-2.example.com:3000";
        let mut gui = two_server_gui();
        open_add(&mut gui);
        gui.act(Act::FormMethod(0));
        let form = gui.servers.form.as_mut().unwrap();
        (form.server, form.username, form.password) = (far.into(), "alice".into(), "pw".into());
        gui.act(Act::FormSubmit);
        let said = gui.servers.form.as_ref().unwrap().error.clone().expect("the warning");
        let last = said.split_whitespace().last().unwrap().to_string();
        let end = last.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<String>();
        // A wide letter's second cell is a blank of its own.
        let bare = |text: &str| text.replace(' ', "");
        let rows = draw(&mut gui);
        assert!(rows.iter().any(|row| bare(row).contains(&bare(&end))), "{code}: {said}\n{}", rows.join("\n"));
    }

    /// A password typed for one address was in the field still, a page on:
    /// under a found server's, or under the next one typed.
    #[test]
    fn a_password_goes_with_the_page_it_was_typed_on() {
        let _en = english();
        let mut gui = two_server_gui();
        open_add(&mut gui);
        gui.act(Act::FormMethod(0));
        let form = gui.servers.form.as_mut().unwrap();
        (form.server, form.username, form.password) = ("http://host:3000".into(), "alice".into(), "pw".into());
        form.insecure_ack = Some(("http://host:3000".into(), Instant::now()));
        gui.act(Act::FormBack);
        gui.act(Act::FormMethod(0));
        let form = gui.servers.form.as_mut().unwrap();
        assert!(form.password.is_empty() && form.server == "http://host:3000" && form.username == "alice", "all but it stays");
        assert!(form.insecure_ack.is_none(), "Back is no yes to what was said of it");
        form.password = "pw".into();
        form.found = vec![crate::discovery::DiscoveredServer {
            name: "Barn".into(),
            base_url: "http://barn.local:3000".into(),
            version: None,
            quick_connect: false,
        }];
        gui.act(Act::FormPick(0));
        let form = gui.servers.form.as_ref().unwrap();
        assert!(form.password.is_empty() && form.server == "http://barn.local:3000");
    }

    #[test]
    fn public_mode_stands_the_credential_fields_down() {
        let _en = english();
        let mut gui = two_server_gui();
        open_add(&mut gui);
        gui.act(Act::FormMethod(0));
        gui.act(Act::FormToggle(4));
        let form = gui.servers.form.as_ref().unwrap();
        assert!(form.public);
        assert!(!form.focusable(1) && !form.focusable(2), "no fields to type a login into");

        // The focus cycle walks server → self-signed → public and back.
        let form = gui.servers.form.as_mut().unwrap();
        form.focus = 0;
        form.step_focus(true);
        assert_eq!(form.focus, 3, "username and password are skipped");

        let all = draw(&mut gui).join("\n");
        assert!(all.contains(&t!("gui.srv.public").to_string()));
    }

    #[test]
    fn an_edit_without_a_password_saves_offline_and_moves_the_token() {
        let scratch = Scratch::new("gui-edit");
        let _ = &scratch;
        let mut config = Config::default();
        config.servers = vec![entry("http://attic.local:3000", Some("paul"))];
        config::set_default_server(&mut config, Some("http://attic.local:3000"));
        config::save(&config).unwrap();
        let mut credentials = config::Credentials::default();
        config::store_token(&mut credentials, "http://attic.local:3000", Some("jwt".into()));
        config::save_credentials(&credentials).unwrap();

        let mut gui = Gui::new(config, true, App::new(None, None, None));
        open_edit(&mut gui, 0);
        let form = gui.servers.form.as_mut().unwrap();
        assert_eq!(form.username, "paul", "the entry prefills");
        form.server = "http://attic.lan:3000".into();
        form.self_signed = true;
        submit_form(&mut gui);

        assert!(gui.servers.form.is_none(), "an offline save closes the form");
        let reloaded = config::load().unwrap();
        assert_eq!(reloaded.servers[0].url, "http://attic.lan:3000");
        assert!(reloaded.servers[0].self_signed);
        assert_eq!(
            reloaded.default_server.as_deref(),
            Some("http://attic.lan:3000"),
            "the default follows the rename"
        );
        let credentials = config::load_credentials().unwrap();
        assert_eq!(config::token_for(&credentials, "http://attic.lan:3000"), Some("jwt".into()));
        assert_eq!(config::token_for(&credentials, "http://attic.local:3000"), None);
    }

    /// Edit asked for an account at a server that has none, and saved nothing
    /// without one: its address could not be put right until "public" was
    /// found and ticked. From the MP3 Player page it is opened to sign in.
    #[test]
    fn an_edit_opens_public_where_there_is_no_account() {
        let office = "http://office.local:3000";
        let mut gui = two_server_gui();
        let opens = |gui: &mut Gui, row: usize| {
            gui.act(Act::SrvEdit(gui.config.servers[row].url.clone()));
            let form = gui.servers.form.as_ref().expect("the edit is up");
            (form.public, form.focus)
        };
        assert_eq!(opens(&mut gui, 0), (false, 0), "paul's");
        assert_eq!(opens(&mut gui, 1), (true, 0));
        edit_signs_in(&mut gui);
        let form = gui.servers.form.as_ref().unwrap();
        assert_eq!((form.public, form.focus, form.server.as_str()), (false, 1, office), "the page's own door");
        // The installer's server has its address locked, and then nothing to
        // type in.
        gui.app.bundled_server = Some(office.into());
        assert_eq!(opens(&mut gui, 1), (true, 3));
        // A token without a name is a sign-in, which a public save drops.
        let mut credentials = config::Credentials::default();
        config::store_token(&mut credentials, office, Some("jwt".into()));
        gui.app.servers = crate::tui::known_servers(&gui.config, &credentials);
        assert_eq!(opens(&mut gui, 1), (false, 1));
        // No door opens an Add on its account.
        gui.act(Act::SrvAdd);
        edit_signs_in(&mut gui);
        assert_eq!(gui.servers.form.as_ref().unwrap().focus, 0);
    }

    /// With a config that would not load nothing is written over it, and
    /// nothing said so: an Add that had answered stood there as if nobody had
    /// pressed Connect, and Make default did nothing.
    #[test]
    fn what_could_not_be_saved_is_said_in_the_form_and_on_the_line() {
        let _en = english();
        let scratch = Scratch::new("gui-unsaved");
        for broken_at_start in [true, false] {
            std::fs::write(scratch.dir.join("config.toml"), "servers = what\n").unwrap();
            let fault = config::load().map(|_| ()).expect_err("it does not load");
            assert!(fault.lines().count() > 1, "{fault}");
            let mut gui = two_server_gui();
            gui.config_ok = !broken_at_start;
            gui.config_fault = broken_at_start.then(|| fault.clone());
            let words = t!("note.settings_save_failed", err = fault.lines().next().unwrap()).to_string();

            for editing in [None, Some("http://office.local:3000".to_string())] {
                open_add(&mut gui);
                let form = gui.servers.form.as_mut().unwrap();
                (form.stage, form.submitting) = (FormStage::Direct, true);
                (form.server, form.password) = ("http://barn.local:3000".into(), "s3cret".into());
                form.editing = editing.clone();
                let (username, token) = (Some("paul".to_string()), Some("jwt".to_string()));
                apply_outcome(&mut gui, Outcome { url: "http://barn.local:3000".into(), username, token, self_signed: false, switch: editing.is_none(), editing, result: Ok(()) });
                let form = gui.servers.form.as_ref().expect("the form stays");
                assert_eq!(form.error.as_deref(), Some(words.as_str()));
                assert_eq!((form.server.as_str(), form.password.as_str(), form.submitting), ("http://barn.local:3000", "", false));
            }
            // An edit that types no password is saved from the form itself.
            gui.act(Act::SrvEdit("http://attic.local:3000".into()));
            gui.servers.form.as_mut().unwrap().server = "http://attic.lan:3000".into();
            submit_form(&mut gui);
            assert_eq!(gui.servers.form.as_ref().expect("the form stays").error.as_deref(), Some(words.as_str()));
            gui.act(Act::FormCancel);

            let office = || "http://office.local:3000".to_string();
            let mut acts = vec![vec![Act::SrvDefault(office())], vec![Act::SrvRemove(office()), Act::SrvConfirm(true)]];
            if broken_at_start {
                acts.push(vec![Act::Row(crate::gui::ROW_GAPLESS)]);
            }
            for presses in acts {
                gui.note = None;
                for act in presses.clone() {
                    // As if the question had stood for a while.
                    gui.servers.asked = None;
                    gui.act(act);
                }
                assert_eq!(gui.note, Some((words.clone(), true)), "{presses:?}");
            }
            assert!(gui.config.servers.len() == 2 && gui.pending.iter().all(|e| !matches!(e, Effect::Api(ApiCmd::Connect { .. }))));
            assert!(config::token_for(&config::load_credentials().unwrap(), "http://barn.local:3000").is_none());
        }
    }

    /// Where the file with the sign-ins could not be read, the one that an Add
    /// or an Edit had made was not kept, and "saved…" or "reaching…" stood over
    /// the word of it at once: the password was asked for again at the next
    /// start, and nobody had said why. A server without an account has none.
    /// One that was added was gone to without it, and asked for the password
    /// at once: it has the one just typed, and says the rest once it is up.
    /// And the words were cut before the one that told what was not saved.
    #[test]
    fn a_sign_in_that_was_not_kept_is_said_where_nothing_stands_over_it() {
        let _en = english();
        let scratch = Scratch::new("gui-unkept");
        let _ = &scratch;
        let (office, barn) = ("http://office.local:3000", "http://barn.local:3000");
        let broken = "not = [toml";
        let unkept = Some(("its sign-in is not saved".to_string(), true));
        let gui = || {
            let mut gui = two_server_gui();
            config::save(&gui.config).unwrap();
            std::fs::write(config::credentials_path().unwrap(), broken).unwrap();
            gui.config_ok = true;
            gui
        };
        let answered = |url: &str, token: Option<&str>, editing: Option<&str>| {
            let (username, token) = (token.map(|_| "paul".to_string()), token.map(str::to_string));
            let (switch, editing) = (editing.is_none(), editing.map(str::to_string));
            Outcome { url: url.into(), username, token, self_signed: false, switch, editing, result: Ok(()) }
        };
        // Edited: a password for it, another address, and neither.
        for (url, token, says) in [(office, Some("ot"), true), (barn, None, true), (office, None, false)] {
            let mut gui = gui();
            apply_outcome(&mut gui, answered(url, token, Some(office)));
            assert_eq!(gui.note == unkept, says, "{url}, {token:?}: {:?}", gui.note);
            assert_eq!(draw(&mut gui).join("\n").contains("its sign-in is not saved"), says, "{url}, {token:?}");
            assert!(gui.config.servers.iter().any(|s| s.url == url));
        }
        // Another address, and no password typed.
        let mut one = gui();
        open_edit(&mut one, 0);
        one.servers.form.as_mut().unwrap().server = "http://attic.lan:3000".into();
        one.app.connected = false;
        one.app.session = Default::default();
        submit_form(&mut one);
        assert_eq!(one.note, unkept);
        // Added: the server is gone to, and says it once it is up.
        for (token, says) in [(Some("bt"), true), (None, false)] {
            let mut gui = gui();
            apply_outcome(&mut gui, answered(barn, token, None));
            assert!(gui.servers.switching.as_deref() == Some(barn) && said(&gui).is_some_and(|line| line.starts_with("reaching")), "{:?}", gui.note);
            assert_eq!(asked_with(&gui), [(barn, token)]);
            deliver(&mut gui, Event::Connected { server: barn.into(), id: barn.into(), username: None, token: None, ping: Box::default() });
            assert_eq!(gui.note == unkept, says, "{token:?}: {:?}", gui.note);
            // The session is saved as it is up, and that fails the same way.
            assert_eq!(gui.pending.contains(&Effect::SaveSession), says);
            next_frame(&mut gui);
            assert_eq!(gui.note == unkept, says, "{token:?}: {:?}", gui.note);
        }
        // Another one that is gone to before that has answered does not say it.
        let mut gui = gui();
        apply_outcome(&mut gui, answered(barn, Some("bt"), None));
        switch_to(&mut gui, 0);
        deliver(&mut gui, Event::Connected { server: ATTIC.into(), id: ATTIC.into(), username: None, token: None, ping: Box::default() });
        assert_eq!(gui.note, None);
        assert_eq!(std::fs::read_to_string(config::credentials_path().unwrap()).unwrap(), broken, "the others' are left as they are");
    }

    /// Where one was in a server is saved as it is left. With a config that
    /// could not be read any more the fault was printed across the page, and
    /// beside the window nowhere.
    #[test]
    fn a_place_that_could_not_be_kept_is_said_once_the_next_server_is_up() {
        let _en = english();
        let _scratch = Scratch::new("gui-place-unkept");
        let (code, barn) = (crate::quickconnect::testing::sample_code(), crate::quickconnect::testing::sample_id());
        let left = |gui: &mut Gui| {
            config::save(&gui.config).unwrap();
            Some((unreadable(), true))
        };
        let up = |id: &str| Event::Connected { server: id.into(), id: id.into(), username: None, token: None, ping: Box::default() };

        // Another one is picked.
        let mut gui = two_server_gui();
        let unsaved = left(&mut gui);
        switch_to(&mut gui, 1);
        assert!(said(&gui).is_some_and(|line| line.starts_with("reaching")), "{:?}", gui.note);
        deliver(&mut gui, up("http://office.local:3000"));
        assert_eq!(gui.note, unsaved);

        // That one fails its first try and is asked again; or before it has
        // answered another is picked, or a pasted code's comes up.
        for way in 0..3 {
            let mut gui = two_server_gui();
            let unsaved = left(&mut gui);
            switch_to(&mut gui, 1);
            match way {
                0 => {
                    deliver(&mut gui, failed("http://office.local:3000", "no answer"));
                    retry(&mut gui);
                    deliver(&mut gui, up("http://office.local:3000"));
                }
                1 => {
                    switch_to(&mut gui, 0);
                    deliver(&mut gui, up(ATTIC));
                }
                _ => {
                    (gui.servers.pending_code, gui.servers.pending_dial) = (Some(code.clone()), Some(barn.clone()));
                    code_hears(&mut gui, up(&barn));
                }
            }
            assert_eq!(gui.note, unsaved, "{way}");
        }

        // Or a pasted code's comes up.
        let mut gui = two_server_gui();
        let unsaved = left(&mut gui);
        (gui.servers.pending_code, gui.servers.pending_dial) = (Some(code), Some(barn.clone()));
        code_hears(&mut gui, up(&barn));
        assert_eq!(gui.note, unsaved);
    }

    /// The App's book was read again before the token an edit moves, or gets,
    /// was filed, and with the address unchanged not at all: the queue's rows
    /// from that server were asked for with none, or with the old one, and
    /// skipped one after another until a server was next connected.
    #[test]
    fn the_book_has_the_token_an_edit_leaves() {
        let _en = english();
        let scratch = Scratch::new("gui-edit-book");
        let _ = &scratch;
        for (new, signed_in) in [("http://attic.lan:3000", false), ("http://attic.lan:3000", true), (ATTIC, true)] {
            let what = format!("{new}, with a password: {signed_in}");
            let config = Config { servers: vec![entry(ATTIC, Some("paul"))], ..Default::default() };
            config::save(&config).unwrap();
            let mut credentials = config::Credentials::default();
            config::store_token(&mut credentials, ATTIC, Some("jwt".into()));
            config::save_credentials(&credentials).unwrap();
            let mut gui = Gui::new(config, true, App::new(None, None, None));
            crate::gui::refresh_book(&mut gui);
            open_edit(&mut gui, 0);
            if signed_in {
                let outcome = Outcome {
                    url: new.into(),
                    username: Some("paul".into()),
                    token: Some("jwt2".into()),
                    self_signed: false,
                    switch: false,
                    editing: Some(ATTIC.into()),
                    result: Ok(()),
                };
                apply_outcome(&mut gui, outcome);
            } else {
                gui.servers.form.as_mut().unwrap().server = new.into();
                submit_form(&mut gui);
            }
            let book: Vec<_> = gui.app.servers.iter().map(|s| (s.id.as_str(), s.token.as_deref())).collect();
            assert_eq!(book, [(new, Some(if signed_in { "jwt2" } else { "jwt" }))], "{what}");
        }
    }

    /// A server that takes its seat by its answer alone was asked for its
    /// top, and that was what a switch then kept of it; the folder of the one
    /// it took the seat of was not kept at all; and a code pasted anew for
    /// the server one is on lost the folder one was in. How far the last
    /// server's rooms were scrolled went on to the next, by a switch too: its
    /// folder opened part of the way down.
    #[test]
    fn a_server_seated_by_its_answer_opens_where_it_was_left() {
        let _en = english();
        let scratch = Scratch::new("gui-seat");
        let _ = &scratch;
        let paired = crate::quickconnect::testing::sample_id();
        let on = |server: &str, path: &str| {
            let moon = ServerEntry { last_path: Some("music/Moon".into()), ..entry(&paired, None) };
            let config = Config { servers: vec![entry(ATTIC, Some("paul")), moon], ..Default::default() };
            config::save(&config).unwrap();
            let mut gui = Gui::new(config, true, App::new(None, None, None));
            (gui.app.session.server_id, gui.app.path) = (server.into(), path.into());
            gui.app.connected = !server.is_empty();
            (gui.files_view.scroll, gui.albums.wall.page) = (40, 3);
            gui
        };
        let answers = |gui: &mut Gui| {
            let (server, id) = (BRIDGE.to_string(), paired.clone());
            code_hears(gui, Event::Connected { server, id, username: None, token: None, ping: Box::default() });
            let folder = |effect: &Effect| if let Effect::Api(ApiCmd::Browse { path, .. }) = effect { Some(path.clone()) } else { None };
            gui.pending.iter().filter_map(folder).collect::<Vec<_>>()
        };
        let dialled = |gui: &mut Gui| {
            gui.servers.pending_dial = Some(paired.clone());
            gui.servers.pending_code = Some(crate::quickconnect::testing::sample_code());
        };

        let mut gui = on(ATTIC, "music/Air");
        dialled(&mut gui);
        assert_eq!(answers(&mut gui), ["music/Moon"], "another server's code");
        assert_eq!((gui.files_view.scroll, gui.albums.wall.page), (0, 0));
        let left = config::load().unwrap();
        let left = left.servers.iter().find(|s| s.url == ATTIC).and_then(|s| s.last_path.as_deref());
        assert_eq!(left, Some("music/Air"), "the one it took the seat of");
        let mut gui = on(&paired, "music/Moon/Deep");
        dialled(&mut gui);
        assert_eq!(answers(&mut gui), ["music/Moon/Deep"], "its own, changed");
        let mut gui = on("", "");
        dialled(&mut gui);
        assert_eq!(answers(&mut gui), ["music/Moon"], "its own, which was gone");
        // Left before it answered, it takes no seat at all: not where the one
        // picked since is up, nor where that is still asked, nor offline.
        for (connected, connecting) in [(true, false), (false, true), (false, false)] {
            let mut gui = on(ATTIC, "music/Air");
            (gui.app.connected, gui.app.connecting) = (connected, connecting);
            let (server, id) = (BRIDGE.to_string(), paired.clone());
            deliver(&mut gui, Event::Connected { server, id, username: None, token: None, ping: Box::default() });
            assert_eq!((gui.app.connected, gui.app.connecting), (connected, connecting));
            assert_eq!((gui.app.session.server_id.as_str(), gui.app.path.as_str()), (ATTIC, "music/Air"));
            assert_eq!((gui.files_view.scroll, gui.albums.wall.page), (40, 3));
        }

        let mut gui = on("", "");
        switch_to(&mut gui, 0);
        assert_eq!((gui.files_view.scroll, gui.albums.wall.page), (0, 0), "a switch");
    }

    /// The address of a parent edited while its peer is browsed over the
    /// peer's own tunnel: that goes by the parent's old address, and was let
    /// go ten seconds on with the session still at it. No press was answered
    /// from then on, until the peer was left and picked again. It is
    /// connected anew, through the parent as it is saved now.
    #[test]
    fn a_peer_on_its_own_tunnel_is_connected_anew_as_its_parents_address_is_edited() {
        let _en = english();
        let scratch = Scratch::new("gui-edit-direct");
        let _ = &scratch;
        let new = "http://attic.lan:3000";
        let (was, is) = (config::peer_identity(ATTIC, 7), config::peer_identity(new, 7));
        let mut config = Config::default();
        let mut shed = entry(&was, None);
        shed.peer = Some(config::PeerEntry { parent: ATTIC.into(), id: 7, name: "Shed".into(), missing: false, hidden: false });
        config.servers = vec![entry(ATTIC, Some("paul")), shed];
        config::save(&config).unwrap();
        let mut credentials = config::Credentials::default();
        config::store_token(&mut credentials, ATTIC, Some("jwt".into()));
        config::save_credentials(&credentials).unwrap();
        let mut gui = Gui::new(config, true, App::new(None, None, None));
        switch_to(&mut gui, 1);
        let (id, ping) = (was.clone(), Box::default());
        deliver(&mut gui, Event::Connected { server: ATTIC.into(), id, username: None, token: None, ping });
        deliver(&mut gui, Event::TunnelUp { id: was.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
        deliver(&mut gui, Event::Retargeted { identity: was, server: BRIDGE.into(), token: Some("guest-T1".into()) });
        assert!(gui.app.session_is_direct());
        gui.app.path = "music/Air".into();
        (gui.app.query, gui.app.editing_query) = ("moon".into(), true);
        gui.app.handle_action(crate::tui::app::Action::Submit);
        assert_eq!(gui.app.searched(), Some("moon"));
        gui.pending.clear();

        open_edit(&mut gui, 0);
        gui.servers.form.as_mut().unwrap().server = new.into();
        submit_form(&mut gui);
        assert_eq!(connects(&gui), [new]);
        assert_eq!(gui.app.searched(), None, "another server may answer there");
        let session = &gui.app.session;
        assert_eq!((&session.server_id, session.token.as_deref()), (&is, Some("jwt")), "not with the guest's token");
        assert_eq!(gui.app.path, "music/Air", "where it was");
        assert_eq!(gui.servers.switching.as_deref(), Some(is.as_str()));
    }

    #[test]
    fn editing_a_parents_url_carries_its_peers_its_rows_and_the_dj_along() {
        // The review's finding: the URL is the identity, and an edit
        // rewrote only the entry — its peers said they had no parent at the
        // next switch, and the queued rows failed at the next launch.
        let scratch = Scratch::new("gui-edit-parent");
        let _ = &scratch;
        let (old, new) = ("http://attic.local:3000", "http://attic.lan:3000");
        let mut config = Config::default();
        let mut shed = entry(&config::peer_identity(old, 7), None);
        shed.peer = Some(config::PeerEntry {
            parent: old.into(),
            id: 7,
            name: "Shed".into(),
            missing: false,
            hidden: false,
        });
        config.servers = vec![entry(old, Some("paul")), shed];
        config.player.autodj_server = Some(config::peer_identity(old, 7));
        config::save(&config).unwrap();

        let mut gui = Gui::new(config, true, App::new(None, None, None));
        let mut on_parent = crate::tui::app::Queued {
            dj: None,
            origin: crate::tui::app::Origin { server: old.into(), peer: None },
            track: crate::api::types::Track { filepath: "a.mp3".into(), metadata: Default::default() },
        };
        let mut on_peer = on_parent.clone();
        on_peer.origin.peer = Some(7);
        on_parent.track.filepath = "b.mp3".into();
        gui.app.queue.items = vec![on_parent, on_peer];
        gui.app.dj_server = Some(config::peer_identity(old, 7));

        open_edit(&mut gui, 0);
        gui.servers.form.as_mut().unwrap().server = new.into();
        submit_form(&mut gui);

        let reloaded = config::load().unwrap();
        let peer = reloaded.servers.iter().find(|s| s.peer.is_some()).expect("the peer entry stays");
        assert_eq!(peer.peer.as_ref().unwrap().parent, new, "the peer's parent link follows");
        assert_eq!(peer.url, config::peer_identity(new, 7), "and so does its minted identity");
        assert_eq!(reloaded.player.autodj_server.as_deref(), Some(config::peer_identity(new, 7).as_str()));
        assert!(gui.app.queue.items.iter().all(|i| i.origin.server == new), "{:?}", gui.app.queue.items);
        assert_eq!(gui.app.dj_server.as_deref(), Some(config::peer_identity(new, 7).as_str()));
        assert!(gui.app.servers.iter().any(|s| s.id == new), "the App's book is reread");
        assert!(gui.app.servers.iter().any(|s| s.peer.as_ref().is_some_and(|(p, _)| p == new)));
    }

    /// A server slow to answer, whose address is edited meanwhile: what it
    /// was asked under the old name was nobody's answer by then, and the
    /// rooms said "reaching…" for as long as they were open, with no Try
    /// again. And one that did not answer, its address put right, was tried
    /// again at the old one. It is asked at the new address, with the token
    /// it has there, by either way an edit is saved, for itself or for a peer
    /// of its.
    #[test]
    fn a_server_whose_address_is_edited_before_it_has_answered_is_asked_at_the_new_one() {
        let _en = english();
        let scratch = Scratch::new("gui-edit-reaching");
        let _ = &scratch;
        let (old, new) = ("http://attic.local:3000", "http://attic.lan:3000");
        for case in 0..8 {
            let [of_a_peer, signed_in, offline] = [1, 2, 4].map(|bit| case & bit != 0);
            let what = format!("a peer's: {of_a_peer}, with a password: {signed_in}, offline: {offline}");
            let mut config = Config::default();
            let mut shed = entry(&config::peer_identity(old, 7), None);
            shed.peer = Some(config::PeerEntry { parent: old.into(), id: 7, name: "Shed".into(), missing: false, hidden: false });
            config.servers = vec![entry(old, Some("paul")), shed];
            config::save(&config).unwrap();
            let mut credentials = config::Credentials::default();
            config::store_token(&mut credentials, old, Some("jwt".into()));
            config::save_credentials(&credentials).unwrap();
            let mut gui = Gui::new(config, true, App::new(None, None, None));
            switch_to(&mut gui, usize::from(of_a_peer));
            assert_eq!(connects(&gui), [old], "{what}");
            let late = if of_a_peer { config::peer_identity(old, 7) } else { old.to_string() };
            if offline {
                deliver(&mut gui, failed(&late, "no answer"));
                gui.app.path = "music/Air".into();
            }
            gui.pending.clear();

            open_edit(&mut gui, 0);
            if signed_in {
                let outcome = Outcome {
                    url: new.into(),
                    username: Some("paul".into()),
                    token: Some("jwt2".into()),
                    self_signed: false,
                    switch: false,
                    editing: Some(old.into()),
                    result: Ok(()),
                };
                apply_outcome(&mut gui, outcome);
            } else {
                gui.servers.form.as_mut().unwrap().server = new.into();
                submit_form(&mut gui);
            }

            assert_eq!(connects(&gui), [new], "{what}");
            assert_eq!(gui.app.path, if offline { "music/Air" } else { "" }, "{what}");
            let token = if signed_in { "jwt2" } else { "jwt" };
            assert_eq!(gui.app.session.token.as_deref(), Some(token), "{what}");
            let id = if of_a_peer { config::peer_identity(new, 7) } else { new.to_string() };
            assert_eq!(gui.servers.switching.as_deref(), Some(id.as_str()), "{what}");
            let answered = |server: &str, id: &str| {
                let (server, id) = (server.to_string(), id.to_string());
                Event::Connected { server, id, username: None, token: None, ping: Box::default() }
            };
            deliver(&mut gui, answered(old, &late));
            assert!(!gui.app.connected, "{what}: the old address is not it");
            deliver(&mut gui, answered(new, &id));
            assert!(gui.app.connected && gui.servers.switching.is_none(), "{what}");
            assert_eq!(gui.app.session.server_id, id, "{what}");
        }
    }

    /// A server that signed the user out, or whose certificate is not
    /// trusted, is put right in Manage Servers. That was saved, and the
    /// session kept what it had: Try again asked for the password just typed,
    /// and every song queued from there was skipped. It is asked again with
    /// what it has now, for itself or for a peer of its.
    #[test]
    fn a_server_edited_while_no_session_is_up_is_asked_with_what_it_has_now() {
        let _en = english();
        let scratch = Scratch::new("gui-edit-signed-out");
        let _ = &scratch;
        let asked = |gui: &mut Gui| -> Vec<(Option<String>, bool)> {
            let connects = |effect: Effect| match effect {
                Effect::Api(ApiCmd::Connect { token, self_signed, .. }) => Some((token, self_signed)),
                _ => None,
            };
            std::mem::take(&mut gui.pending).into_iter().filter_map(connects).collect()
        };
        let signs_in = |gui: &mut Gui, token: &str| {
            let (url, username, token) = (ATTIC.to_string(), Some("paul".to_string()), Some(token.to_string()));
            apply_outcome(gui, Outcome { url, username, token, self_signed: false, switch: false, editing: Some(ATTIC.into()), result: Ok(()) });
        };
        for (of_a_peer, still_out) in [(false, false), (false, true), (true, false), (true, true)] {
            let what = format!("a peer's: {of_a_peer}, still out: {still_out}");
            let id = if of_a_peer { config::peer_identity(ATTIC, 7) } else { ATTIC.to_string() };
            let mut shed = entry(&config::peer_identity(ATTIC, 7), None);
            shed.peer = Some(config::PeerEntry { parent: ATTIC.into(), id: 7, name: "Shed".into(), missing: false, hidden: false });
            let config = Config { servers: vec![entry(ATTIC, Some("paul")), shed], ..Default::default() };
            config::save(&config).unwrap();
            let mut credentials = config::Credentials::default();
            config::store_token(&mut credentials, ATTIC, Some("old".into()));
            config::save_credentials(&credentials).unwrap();
            let mut gui = Gui::new(config, true, App::new(None, None, None));
            switch_to(&mut gui, usize::from(of_a_peer));
            assert_eq!(asked(&mut gui), [(Some("old".into()), false)], "{what}");
            let turned_away = || Event::NeedsLogin { server: ATTIC.into(), id: id.clone(), token: Some("old".into()) };
            if !still_out {
                deliver(&mut gui, turned_away());
                gui.act(Act::FormCancel);
            }

            signs_in(&mut gui, "new");
            assert_eq!(asked(&mut gui), [(Some("new".into()), false)], "{what}");
            assert_eq!(gui.servers.switching.as_deref(), Some(id.as_str()), "{what}");
            if still_out {
                deliver(&mut gui, turned_away());
                assert!(gui.servers.form.is_none() && gui.app.connecting, "{what}: that was the old one's");
            }
            // An edit that types no password: its certificate is trusted now,
            // and then nothing it is asked with has changed.
            for (self_signed, asks) in [(true, vec![(Some("new".to_string()), true)]), (true, Vec::new())] {
                let row = gui.config.servers.iter().position(|s| s.url == ATTIC).unwrap();
                open_edit(&mut gui, row);
                gui.servers.form.as_mut().unwrap().self_signed = self_signed;
                submit_form(&mut gui);
                assert_eq!(asked(&mut gui), asks, "{what}");
            }
            // One that is up goes on with what it has: a refusal of that is
            // known by it.
            deliver(&mut gui, Event::Connected { server: ATTIC.into(), id, username: None, token: None, ping: Box::default() });
            gui.pending.clear();
            signs_in(&mut gui, "newer");
            assert!(gui.app.connected && asked(&mut gui).is_empty(), "{what}");
            assert_eq!(gui.app.session.token.as_deref(), Some("new"), "{what}");
        }
    }

    /// A sign-in put right in Manage servers while its server was browsed was
    /// saved, and used from the next connect on: the old token went out with
    /// every ask until then, and the first that was refused asked for the
    /// password just typed. The session goes on where it is with the new one,
    /// a peer's of that server too. As somebody else it is connected anew, in
    /// the folder it is in; and the name that was typed stays, where the
    /// session wrote its own back as the server was left.
    #[test]
    fn a_session_that_is_up_goes_on_with_the_sign_in_that_an_edit_saved() {
        let _en = english();
        let scratch = Scratch::new("gui-edit-connected");
        let _ = &scratch;
        let edited = |gui: &mut Gui, url: &str, username: &str, token: &str| {
            let (url, username, token) = (url.to_string(), Some(username.to_string()), Some(token.to_string()));
            apply_outcome(gui, Outcome { url, username, token, self_signed: false, switch: false, editing: Some(ATTIC.into()), result: Ok(()) });
        };
        let moves = |gui: &mut Gui| -> Vec<(String, String, Option<String>, Option<i64>)> {
            let of = |effect: Effect| match effect {
                Effect::Api(ApiCmd::Retarget { identity, server, token, peer, .. }) => Some((identity, server, token, peer)),
                _ => None,
            };
            std::mem::take(&mut gui.pending).into_iter().filter_map(of).collect()
        };
        for row in [None, Some(7)] {
            let id = row.map_or(ATTIC.to_string(), |row| config::peer_identity(ATTIC, row));
            let up = || {
                let mut shed = entry(&config::peer_identity(ATTIC, 7), None);
                shed.peer = Some(config::PeerEntry { parent: ATTIC.into(), id: 7, name: "Shed".into(), missing: false, hidden: false });
                let config = Config { servers: vec![entry(ATTIC, Some("paul")), shed], ..Default::default() };
                config::save(&config).unwrap();
                let mut credentials = config::Credentials::default();
                config::store_token(&mut credentials, ATTIC, Some("old".into()));
                config::save_credentials(&credentials).unwrap();
                let mut gui = Gui::new(config, true, App::new(None, None, None));
                switch_to(&mut gui, usize::from(row.is_some()));
                let (server, id) = (ATTIC.to_string(), id.clone());
                deliver(&mut gui, Event::Connected { server, id, username: None, token: None, ping: Box::default() });
                gui.app.path = "music/Air".into();
                gui.pending.clear();
                gui
            };
            let mut gui = up();
            edited(&mut gui, ATTIC, "paul", "new");
            assert_eq!(moves(&mut gui), [(id.clone(), ATTIC.to_string(), Some("new".to_string()), row)], "{id}");
            deliver(&mut gui, Event::Retargeted { identity: id.clone(), server: ATTIC.into(), token: Some("new".into()) });
            assert!(gui.app.connected && gui.app.session.token.as_deref() == Some("new"), "{id}");
            assert_eq!(gui.app.path, "music/Air", "{id}");

            let mut gui = up();
            edited(&mut gui, ATTIC, "ann", "ann's");
            assert_eq!(asked_with(&gui), [(ATTIC, Some("ann's"))], "{id}, as somebody else");
            assert_eq!(gui.app.path, "music/Air", "{id}, as somebody else");
            let saved = config::load().unwrap();
            let name = saved.servers.iter().find(|s| s.url == ATTIC).and_then(|s| s.username.clone());
            assert_eq!(name.as_deref(), Some("ann"), "{id}");

            // With its address edited as well, the session is at the old one
            // still, where another server may answer: that is not told.
            let mut gui = up();
            edited(&mut gui, "http://attic.lan:3000", "paul", "new");
            assert!(moves(&mut gui).is_empty(), "{id}, at another address");
        }
        // A peer that is read over its own tunnel is shown its guest's ticket
        // alone, whoever signs in at the parent now.
        for username in ["paul", "ann"] {
            let (mut gui, id) = reaching_a_peer_directly();
            let token = || Some("guest-T1".to_string());
            deliver(&mut gui, Event::Connected { server: BRIDGE.into(), id: id.clone(), username: None, token: token(), ping: Box::default() });
            gui.pending.clear();
            edited(&mut gui, ATTIC, username, "new");
            assert!(gui.app.connected && asked_with(&gui).is_empty() && moves(&mut gui).is_empty(), "{username}");
            assert_eq!((gui.app.session.server.as_str(), gui.app.session.token.clone()), (BRIDGE, token()), "{username}");
        }
    }

    /// The server one is on, added again with a new password or as somebody
    /// else: the form went without a word, and the session went on with the
    /// sign-in it had. As the server was left, the old name was written back
    /// beside the other account's token. It goes on as after an edit. From a
    /// peer of it the Add is a switch, as from any other server.
    #[test]
    fn the_server_one_is_on_added_again_goes_on_with_the_sign_in_just_typed() {
        let _en = english();
        let _scratch = Scratch::new("gui-added-again");
        let on_attic = || {
            let mut gui = two_server_gui();
            gui.config_ok = true;
            config::save(&gui.config).unwrap();
            (gui.app.session.username, gui.app.session.token) = (Some("paul".into()), Some("at".into()));
            gui
        };
        let add = |gui: &mut Gui, username: &str, token: &str| {
            let (url, username, token) = (ATTIC.to_string(), Some(username.to_string()), Some(token.to_string()));
            apply_outcome(gui, Outcome { url, username, token, self_signed: false, switch: true, editing: None, result: Ok(()) });
        };
        let mut gui = on_attic();
        add(&mut gui, "paul", "at2");
        let moves = |effect: &Effect| matches!(effect, Effect::Api(ApiCmd::Retarget { token, .. }) if token.as_deref() == Some("at2"));
        assert!(gui.app.connected && gui.pending.iter().any(moves), "{:?}", gui.pending);
        assert!(said(&gui).is_some_and(|line| line.starts_with("saved")), "{:?}", gui.note);

        let mut gui = on_attic();
        add(&mut gui, "ann", "ann's");
        assert_eq!(asked_with(&gui), [(ATTIC, Some("ann's"))]);
        assert!(said(&gui).is_some_and(|line| line.starts_with("reaching")), "{:?}", gui.note);
        assert_eq!(gui.config.servers[saved_at(&gui, ATTIC)].username.as_deref(), Some("ann"), "written as the old session ended");

        let (mut gui, nas) = reaching_nas();
        answers(&mut gui, &nas);
        add(&mut gui, "paul", "at2");
        assert_eq!(asked_with(&gui), [(ATTIC, Some("at2"))], "a switch");
        assert_eq!(gui.app.session.server_id, ATTIC);
    }

    #[test]
    fn the_room_and_the_dropdown_scroll_to_the_cursor_and_under_the_wheel() {
        let _en = english();
        // The review's finding: past about twelve entries the cursor walked
        // onto rows that were never drawn and the add row was gone. Peers
        // are added automatically, so the count is reachable.
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        let config = Config {
            servers: (0..30).map(|i| entry(&format!("http://srv{i:02}.local:3000"), None)).collect(),
            ..Config::default()
        };
        let mut gui = Gui::new(config, false, App::new(None, None, None));
        gui.active = super::super::SETTINGS_NAV;
        gui.queue_open = false;
        open_room(&mut gui);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("srv00.local") && !all.contains("srv29.local"), "a window of rows:\n{all}");
        for _ in 0..30 {
            handle_key(&mut gui, KeyEvent::from(KeyCode::Down));
        }
        assert_eq!(gui.servers.cursor, 30, "the add row");
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("srv29.local") && !all.contains("srv00.local"), "the window followed the cursor:\n{all}");
        assert!(all.contains(&format!("+ {}", t!("gui.srv.add"))), "the add row is drawn under the cursor");
        wheel(&mut gui, -40);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("srv00.local"), "the wheel scrolls back without moving the cursor:\n{all}");
        assert_eq!(gui.servers.cursor, 30);
        handle_key(&mut gui, KeyEvent::from(KeyCode::Up));
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("srv29.local"), "a key brings the cursor back into view:\n{all}");

        // The header dropdown windows its rows the same way (the room is
        // closed first, so its rows are not what the buffer shows).
        handle_key(&mut gui, KeyEvent::from(KeyCode::Esc));
        assert!(gui.settings_room.is_none());
        gui.act(Act::SrvMenu);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("srv00.local") && !all.contains("srv28.local"), "{all}");
        wheel_dropdown(&mut gui, 40);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("srv28.local") && !all.contains("srv00.local"), "{all}");
    }

    #[test]
    fn the_room_lists_servers_with_their_marks_and_removes_with_secrets() {
        let _en = english();
        let scratch = Scratch::new("gui-room");
        let _ = &scratch;
        let mut config = Config::default();
        config.servers = vec![
            entry("http://attic.local:3000", Some("paul")),
            entry("mstream+iroh://endpointabcdef123456", None),
        ];
        config::set_default_server(&mut config, Some("http://attic.local:3000"));
        config::save(&config).unwrap();
        let mut credentials = config::Credentials::default();
        config::store_pairing(
            &mut credentials,
            "mstream+iroh://endpointabcdef123456",
            Some("mstr1:thecode".into()),
        );
        config::save_credentials(&credentials).unwrap();

        let mut gui = Gui::new(config, true, App::new(None, None, None));
        gui.active = super::super::SETTINGS_NAV;
        gui.queue_open = false;
        open_room(&mut gui);
        let star = if legacy_conhost() { "*" } else { "★" };
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("attic.local"), "direct servers by address");
        assert!(all.contains("quick connect"), "tunnels by their friendly name");
        assert!(all.contains(star), "the default wears its star");
        assert!(all.contains("paul"), "who signs in is a column");

        // Remove the tunnel: confirm, and the pairing code goes with it.
        gui.act(Act::SrvRow(1));
        gui.act(Act::SrvRemove(gui.config.servers[1].url.clone()));
        assert_eq!(gui.servers.confirm.as_deref(), Some("mstream+iroh://endpointabcdef123456"));
        let all = draw(&mut gui).join("\n");
        // Wrapped across the modal's width, so ask for a stable fragment.
        assert!(all.contains("pairing code"), "removal says what a tunnel loses");
        answer_yes(&mut gui);
        assert_eq!(gui.config.servers.len(), 1);
        let credentials = config::load_credentials().unwrap();
        assert_eq!(
            config::pairing_for(&credentials, "mstream+iroh://endpointabcdef123456"),
            None,
            "removing a server is the one flow that drops its code"
        );
    }

    /// The question kept the number of a row, and a session saved while it
    /// stood puts its server first in the list: it named the server above
    /// then, and Yes removed that one, with its token and its pairing code.
    #[test]
    fn the_remove_question_stays_with_its_server_as_the_list_changes() {
        let _en = english();
        let scratch = Scratch::new("gui-remove-order");
        let _ = &scratch;
        let [attic, barn, office] = ["http://attic.local:3000", "http://barn.local:3000", "http://office.local:3000"];
        let config = Config { servers: [attic, barn, office].map(|url| entry(url, None)).to_vec(), ..Default::default() };
        config::save(&config).unwrap();
        let mut gui = Gui::new(config, true, App::new(None, None, None));
        let asks = |gui: &mut Gui, name: &str| draw(gui).join("\n").contains(&*t!("gui.srv.remove_body", server = name));
        gui.act(Act::SrvRemove(gui.config.servers[1].url.clone()));
        assert!(asks(&mut gui, barn));
        config::touch_server(&mut gui.config, office, None);
        config::save(&gui.config).unwrap();
        assert!(asks(&mut gui, barn));
        answer_yes(&mut gui);
        let left: Vec<&str> = gui.config.servers.iter().map(|s| s.url.as_str()).collect();
        assert_eq!(left, [office, attic]);
        // Gone by itself, it is asked about no longer.
        gui.act(Act::SrvRemove(gui.config.servers[1].url.clone()));
        gui.config.servers.pop();
        draw(&mut gui);
        assert!(gui.servers.confirm.is_none());
    }

    /// The verbs of Manage servers and the menu's rows kept the number of a
    /// row as well. A session saved between the draw and the press puts its
    /// server first: "edit" and "remove" were another server's then, and Make
    /// default, which reads the settings again, switched to another than the
    /// one it had just starred, where another player had changed their order.
    #[test]
    fn a_verb_pressed_as_the_list_is_reordered_is_its_own_servers() {
        let _en = english();
        let _scratch = Scratch::new("gui-verbs-order");
        let [attic, barn, office] = ["http://attic.local:3000", "http://barn.local:3000", "http://office.local:3000"];
        type Is = fn(&Gui) -> Option<&str>;
        let session: Is = |gui| Some(gui.app.session.server_id.as_str());
        let editing: Is = |gui| gui.servers.form.as_ref().and_then(|form| form.editing.as_deref());
        let asked: Is = |gui| gui.servers.confirm.as_deref();
        let default: Is = |gui| gui.config.default_server.as_deref();
        let verbs = [
            ("gui.srv.act_switch", vec![session]),
            ("gui.srv.act_edit", vec![editing]),
            ("gui.srv.act_remove", vec![asked]),
            ("gui.srv.act_default", vec![default, session]),
        ];
        for menu in [false, true] {
            // A row of the menu switches.
            for (verb, answers) in verbs.iter().take(if menu { 1 } else { verbs.len() }) {
                for known in [true, false] {
                    let what = format!("{verb}, in the menu: {menu}, the new order is known: {known}");
                    let config = Config { servers: [attic, barn, office].map(|url| entry(url, None)).to_vec(), ..Default::default() };
                    config::save(&config).unwrap();
                    let mut gui = Gui::new(config, true, App::new(None, None, None));
                    gui.queue_open = false;
                    if menu {
                        gui.act(Act::SrvMenu);
                    } else {
                        gui.active = super::super::SETTINGS_NAV;
                        gui.settings_room = Some(SettingsRoom::Servers);
                        gui.servers.cursor = 1;
                    }
                    let word = if menu { barn.to_string() } else { t!(*verb).to_string() };
                    let rows = draw(&mut gui);
                    let (y, row) = rows.iter().enumerate().rfind(|(_, row)| row.contains(&word)).expect("it is drawn");
                    let x = row[..row.find(&word).unwrap()].chars().count();
                    let pressed = gui.ui.hit(ratatui::layout::Position { x: x as u16, y: y as u16 }).expect("it is pressed");
                    let mut now = gui.config.clone();
                    config::touch_server(&mut now, office, None);
                    config::save(&now).unwrap();
                    if known {
                        gui.config = now;
                    }
                    gui.act(pressed);
                    for is in answers {
                        assert_eq!(is(&gui), Some(barn), "{what}");
                    }
                }
            }
        }
    }

    /// The light of Manage servers kept the number of its row, and the keys
    /// went by that. A server that is switched to goes to the front of the list
    /// as it opens, and the light was then on the one that had come down into
    /// its place: "d" made that one the default, and switched to it. The light
    /// goes with its server, and with its new address too; where the server is
    /// taken off the list, what stands in its place then has it.
    #[test]
    fn the_light_goes_with_its_server_as_the_list_is_reordered() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        let _en = english();
        let _scratch = Scratch::new("gui-light-order");
        let [barn, moved, office] = ["http://barn.local:3000", "http://barn.lan:3000", "http://office.local:3000"];
        let key = |gui: &mut Gui, code: char| handle_key(gui, KeyEvent::from(KeyCode::Char(code)));
        let lit = |gui: &Gui| cursor_entry(gui).map(|entry| entry.url.clone());
        let switched_to_barn = || {
            let config = Config { servers: [ATTIC, barn, office].map(|url| entry(url, Some("paul"))).to_vec(), ..Default::default() };
            config::save(&config).unwrap();
            // Signed in there: such a session is saved as it opens.
            let mut credentials = config::load_credentials().unwrap();
            config::store_token(&mut credentials, barn, Some("jwt".into()));
            config::save_credentials(&credentials).unwrap();
            let mut gui = Gui::new(config, true, App::new(Some(ATTIC.into()), None, None));
            (gui.app.connected, gui.queue_open) = (true, false);
            (gui.active, gui.settings_room) = (super::super::SETTINGS_NAV, Some(SettingsRoom::Servers));
            draw(&mut gui);
            for code in [KeyCode::Down, KeyCode::Enter] {
                handle_key(&mut gui, KeyEvent::from(code));
            }
            deliver(&mut gui, Event::Connected { server: barn.into(), id: barn.into(), username: None, token: None, ping: Box::default() });
            next_frame(&mut gui);
            assert_eq!(gui.config.servers[0].url, barn, "it went to the front");
            assert_eq!(lit(&gui).as_deref(), Some(barn));
            gui
        };
        let mut gui = switched_to_barn();
        key(&mut gui, 'd');
        assert_eq!((gui.config.default_server.as_deref(), gui.app.session.server_id.as_str()), (Some(barn), barn));

        // Its address is edited where another player has written the list in
        // an order of its own.
        let mut now = gui.config.clone();
        config::touch_server(&mut now, office, None);
        config::save(&now).unwrap();
        // Known already, so that nobody goes to ask it.
        gui.servers.versions.insert(moved.into(), Probe::Version("5.13.2".into()));
        key(&mut gui, 'e');
        gui.servers.form.as_mut().expect("its edit").server = moved.into();
        submit_form(&mut gui);
        assert_eq!(gui.config.servers[1].url, moved);
        assert_eq!(lit(&gui).as_deref(), Some(moved));

        let mut gui = switched_to_barn();
        key(&mut gui, 'x');
        key(&mut gui, 'y');
        assert_eq!(gui.config.servers.len(), 2);
        assert_eq!(lit(&gui).as_deref(), Some(ATTIC), "the next in the list");
    }

    /// With more servers than the room has rows for, the one switched to went
    /// out of view as it went to the front, and the light with it. The rows
    /// shown follow it there, but not where the wheel had left the light
    /// behind.
    #[test]
    fn the_rows_follow_the_light_as_its_server_goes_to_the_front() {
        let _en = english();
        let url = |i: usize| format!("http://srv{i:02}.local:3000");
        let config = Config { servers: (0..30).map(|i| entry(&url(i), None)).collect(), ..Default::default() };
        let mut gui = Gui::new(config, false, App::new(None, None, None));
        gui.queue_open = false;
        (gui.active, gui.settings_room) = (super::super::SETTINGS_NAV, Some(SettingsRoom::Servers));
        gui.act(Act::SrvRow(25));
        gui.servers.reveal = true;
        draw(&mut gui);
        assert!(gui.servers.scroll > 0);
        config::touch_server(&mut gui.config, &url(25), None);
        draw(&mut gui);
        assert_eq!((gui.servers.cursor, gui.servers.scroll), (0, 0));

        gui.act(Act::SrvRow(25));
        draw(&mut gui);
        config::touch_server(&mut gui.config, &url(28), None);
        draw(&mut gui);
        assert_eq!((gui.servers.cursor, gui.servers.scroll), (26, 0), "the light was out of view");
    }

    /// With a server added from the row at its end the list was a row longer,
    /// and the light was on the server that had come to stand there.
    #[test]
    fn a_server_that_was_added_has_the_light() {
        let _en = english();
        let _scratch = Scratch::new("gui-light-added");
        let barn = "http://barn.local:3000";
        let (code, shed) = crate::quickconnect::testing::code_for(1);
        let on_the_add_row = || {
            let mut gui = two_server_gui();
            (gui.config_ok, gui.queue_open) = (true, false);
            config::save(&gui.config).unwrap();
            (gui.active, gui.settings_room) = (super::super::SETTINGS_NAV, Some(SettingsRoom::Servers));
            gui.act(Act::SrvRow(2));
            draw(&mut gui);
            assert!(cursor_entry(&gui).is_none());
            gui
        };
        let mut gui = on_the_add_row();
        // Known already, so that nobody goes to ask it.
        gui.servers.versions.insert(barn.into(), Probe::Version("5.13.2".into()));
        let (username, token) = (Some("paul".to_string()), Some("bt".to_string()));
        apply_outcome(&mut gui, Outcome { url: barn.into(), username, token, self_signed: false, switch: true, editing: None, result: Ok(()) });
        assert_eq!(gui.config.servers.len(), 3);
        assert_eq!(cursor_entry(&gui).map(|entry| entry.url.as_str()), Some(barn));

        // By a pasted code it is in the list once its session is saved.
        let mut gui = on_the_add_row();
        (gui.servers.pending_code, gui.servers.pending_dial) = (Some(code), Some(shed.clone()));
        code_hears(&mut gui, Event::Connected { server: BRIDGE.into(), id: shed.clone(), username: None, token: None, ping: Box::default() });
        next_frame(&mut gui);
        assert_eq!(gui.config.servers.len(), 3);
        assert_eq!(cursor_entry(&gui).map(|entry| entry.url.as_str()), Some(shed.as_str()));
    }

    /// The window's script prints the acts it finds under the pointer. They
    /// name a server that is reached by a pairing code by its public key, and
    /// have nothing of the code, which lets anybody in who has it.
    #[test]
    fn no_act_of_a_paired_server_shows_its_code() {
        let _en = english();
        let _scratch = Scratch::new("gui-acts-code");
        let (code, barn) = crate::quickconnect::testing::code_for(1);
        let config = Config { servers: vec![entry(ATTIC, None), entry(&barn, None)], ..Default::default() };
        let mut credentials = config::Credentials::default();
        config::store_pairing(&mut credentials, &barn, Some(code.clone()));
        config::save_credentials(&credentials).unwrap();
        let mut gui = Gui::new(config, true, App::new(None, None, None));
        gui.active = super::super::SETTINGS_NAV;
        gui.settings_room = Some(SettingsRoom::Servers);
        (gui.queue_open, gui.servers.cursor) = (false, 1);
        let dumped = |gui: &mut Gui| {
            draw(gui);
            let screen = Rect { x: 0, y: 0, width: 100, height: 30 };
            screen.positions().filter_map(|at| gui.ui.hit(at)).map(|act| format!("{act:?}")).collect::<Vec<_>>().join("\n")
        };
        for shown in ["the room", "its code", "the menu"] {
            if shown == "its code" {
                gui.act(Act::SrvQr(barn.clone()));
                assert!(gui.servers.qr.as_ref().is_some_and(|qr| qr.code == code));
            } else if shown == "the menu" {
                gui.act(Act::QrClose);
                gui.act(Act::SrvMenu);
            }
            let dumped = dumped(&mut gui);
            assert!(!dumped.contains(&code), "{shown}");
            assert!(shown == "its code" || dumped.contains(&barn), "{shown} names it");
        }
    }

    /// Remove was lit and stood first, in a red frame with a cross, as if it
    /// were the answer to give, and Enter gave none. A peer that is shared no
    /// longer was asked about as a server of the reader's own.
    #[test]
    fn the_remove_question_lights_the_safe_answer_and_forget_has_its_own_words() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        let _en = english();
        let mut gui = two_server_gui();
        gui.queue_open = false;
        gui.config.servers.push(ServerEntry {
            peer: Some(config::PeerEntry {
                parent: "http://attic.local:3000".into(),
                id: 3,
                name: "Barn".into(),
                missing: true,
                hidden: false,
            }),
            ..entry(&config::peer_identity("http://attic.local:3000", 3), None)
        });
        // The answers' frames, and the colour that each is drawn in.
        let buttons = |gui: &mut Gui| {
            let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
            terminal.draw(|frame| super::super::render(frame, gui)).unwrap();
            [false, true].map(|yes| {
                let answers: Vec<Rect> = gui.ui.clicks.iter().filter(|(_, act)| *act == Act::SrvConfirm(yes)).map(|(rect, _)| *rect).collect();
                assert_eq!(answers.len(), 1, "no cross says it too: {answers:?}");
                (answers[0], terminal.backend().buffer()[(answers[0].x, answers[0].y)].fg)
            })
        };
        for (index, title, verb) in [(1, "REMOVE SERVER", "Remove"), (2, "FORGET SERVER", "Forget")] {
            gui.act(Act::SrvRemove(gui.config.servers[index].url.clone()));
            gui.ui.pointer = None;
            let [(keep, lit), (go, rest)] = buttons(&mut gui);
            assert!(keep.right() < go.x, "{title}: the safe answer is first");
            assert_eq!((lit, rest), (th().accent, th().dim), "{title}");
            gui.ui.pointer = Some(Position { x: go.x + 1, y: go.y + 1 });
            assert_eq!(buttons(&mut gui)[1].1, th().danger, "{title}: red under the pointer");
            let rows = draw(&mut gui);
            assert!(rows.iter().any(|row| row.contains(title)), "{title}: {rows:#?}");
            let said = &rows[go.y as usize + 1];
            assert!(said.contains("Keep") && said.contains(verb), "{title}: {said}");
            handle_key(&mut gui, KeyEvent::from(KeyCode::Enter));
            assert!(gui.servers.confirm.is_none(), "{title}: Enter keeps it");
            assert_eq!(gui.config.servers.len(), 3);
        }
    }

    /// At the size the window opens in, with some ten servers in the list, the
    /// question's Remove comes up under the pointer that asked. The second half
    /// of a double click took the server off the list, its sign-in and its
    /// pairing code with it, before the question was read.
    #[test]
    fn a_double_click_on_a_servers_remove_asks_and_removes_nothing() {
        use ratatui::crossterm::event::{Event as TermEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        let _en = english();
        let scratch = Scratch::new("gui-remove-twice");
        let _ = &scratch;
        let url = |n: usize| if n == 0 { ATTIC.to_string() } else { format!("http://office{n}.local:3000") };
        let mut config = Config { servers: (0..10).map(|n| entry(&url(n), None)).collect(), ..Default::default() };
        config::set_default_server(&mut config, Some(ATTIC));
        config::save(&config).unwrap();
        let mut gui = Gui::new(config, true, App::new(Some(ATTIC.into()), None, None));
        (gui.app.connected, gui.queue_open) = (true, false);
        (gui.active, gui.settings_room) = (super::super::SETTINGS_NAV, Some(SettingsRoom::Servers));

        // The cell that is both: on the question's Remove, and on the word of
        // the row that is under it.
        gui.act(Act::SrvRemove(ATTIC.into()));
        draw(&mut gui);
        let screen = Rect { x: 0, y: 0, width: 100, height: 30 };
        let yes: Vec<Position> = screen.positions().filter(|at| gui.ui.hit(*at) == Some(Act::SrvConfirm(true))).collect();
        gui.act(Act::SrvConfirm(false));
        draw(&mut gui);
        let both = yes.into_iter().find(|at| gui.ui.hit(*at) == Some(Act::SrvRemove(ATTIC.into())));
        let at = both.expect("the two lie in one place at this size");
        let press = |gui: &mut Gui| {
            let mut ctx = super::super::tests::quiet_ctx(gui);
            for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
                let event = MouseEvent { kind, column: at.x, row: at.y, modifiers: KeyModifiers::NONE };
                super::super::input(gui, &mut ctx, TermEvent::Mouse(event));
            }
        };

        press(&mut gui);
        assert_eq!(gui.servers.confirm.as_deref(), Some(ATTIC), "the first press asks");
        draw(&mut gui);
        // The second is as soon after it, however long this thread stood
        // still: a time still to come is no time gone.
        gui.servers.asked = gui.servers.asked.map(|_| Instant::now() + Duration::from_secs(60));
        press(&mut gui);
        assert_eq!(gui.servers.confirm.as_deref(), Some(ATTIC), "it asks still");
        assert_eq!(gui.config.servers.len(), 10);
        // A press that comes later is meant for the question.
        gui.servers.asked = Some(Instant::now() - DOUBLE_CLICK);
        press(&mut gui);
        assert!(gui.servers.confirm.is_none() && place_of(&gui, ATTIC).is_none());
        // The key is nobody's second click, however soon.
        gui.act(Act::SrvRemove(url(1)));
        answer_yes(&mut gui);
        assert_eq!(gui.config.servers.len(), 8);
    }

    /// Removed while it was browsed, a server was in the list again with the
    /// next switch, or as the player closed.
    #[test]
    fn a_server_removed_while_it_is_browsed_is_not_listed_again() {
        let _en = english();
        let scratch = Scratch::new("gui-remove-browsed");
        let _ = &scratch;
        let [attic, office] = [ATTIC, "http://office.local:3000"];
        let config = Config { servers: [attic, office].map(|url| entry(url, None)).to_vec(), ..Default::default() };
        config::save(&config).unwrap();
        let mut gui = Gui::new(config, true, App::new(None, None, None));
        let answered = |gui: &mut Gui, id: &str| {
            let (server, id) = (id.to_string(), id.to_string());
            deliver(gui, Event::Connected { server, id, username: None, token: None, ping: Box::default() });
        };
        switch_to(&mut gui, 0);
        answered(&mut gui, attic);
        gui.act(Act::SrvRemove(gui.config.servers[0].url.clone()));
        answer_yes(&mut gui);
        assert!(gui.app.connected && gui.app.session.server_id == attic, "it plays on");
        switch_to(&mut gui, 0);
        answered(&mut gui, office);
        assert_eq!(gui.app.session.server_id, office);
        let listed: Vec<String> = config::load().unwrap().servers.into_iter().map(|s| s.url).collect();
        assert_eq!(listed, [office]);
    }

    /// Removed, a Quick Connect server is listed again by its code pasted
    /// anew, and by nothing else.
    #[test]
    fn a_removed_servers_code_pasted_again_lists_it() {
        let _en = english();
        let scratch = Scratch::new("gui-remove-paste");
        let _ = &scratch;
        let (code, barn) = crate::quickconnect::testing::code_for(1);
        let config = Config { servers: vec![entry(&barn, None)], ..Default::default() };
        config::save(&config).unwrap();
        let mut credentials = config::Credentials::default();
        config::store_pairing(&mut credentials, &barn, Some(code.clone()));
        config::save_credentials(&credentials).unwrap();
        let mut gui = Gui::new(config, true, App::new(None, None, None));
        let answered = |gui: &mut Gui| {
            let (server, id) = (BRIDGE.to_string(), barn.clone());
            let answer = Event::Connected { server, id, username: None, token: None, ping: Box::default() };
            if gui.servers.pending_dial.is_some() { code_hears(gui, answer) } else { deliver(gui, answer) }
            for effect in std::mem::take(&mut gui.pending) {
                if effect == Effect::SaveSession {
                    crate::tui::save_login(&gui.app).unwrap();
                }
            }
            let credentials = config::load_credentials().unwrap();
            (config::load().unwrap().servers.len(), config::pairing_for(&credentials, &barn))
        };
        // Removed while it is being reached, it opens, and that is all.
        switch_to(&mut gui, 0);
        gui.act(Act::SrvRemove(gui.config.servers[0].url.clone()));
        answer_yes(&mut gui);
        assert_eq!(answered(&mut gui), (0, None));
        assert!(gui.app.connected);
        gui.servers.pending_dial = Some(barn.clone());
        gui.servers.pending_code = Some(code.clone());
        assert_eq!(answered(&mut gui), (1, Some(code.clone())));
    }

    #[test]
    fn the_bundled_server_cannot_be_removed_and_keeps_its_address() {
        let _en = english();
        use super::super::SETTINGS_NAV;
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        // Contract clauses 52 and 53: no Remove verb, the note instead of a
        // confirmation, and an edit form whose address takes no key.
        let mut gui = two_server_gui();
        gui.app.bundled_server = Some("http://attic.local:3000".into());
        gui.queue_open = false;
        gui.active = SETTINGS_NAV;
        // The footer is a setting on this surface, off by default.
        gui.config.gui.key_hints = true;
        open_room(&mut gui);
        let text = draw(&mut gui).join("\n");
        assert!(text.contains(&t!("gui.srv.bundled").to_string()), "the mark: {text}");
        assert!(!text.contains(&t!("gui.srv.act_remove").to_string()), "no remove verb: {text}");
        assert!(text.contains(&t!("gui.tips.servers_bundled").to_string()), "the tips drop x: {text}");

        handle_key(&mut gui, KeyEvent::from(KeyCode::Char('x')));
        assert!(gui.servers.confirm.is_none(), "x asks nothing");
        assert_eq!(gui.note.as_ref().map(|n| n.0.as_str()), Some(t!("gui.srv.bundled_note").as_ref()));

        // The other server is as removable as ever.
        gui.act(Act::SrvRow(1));
        let text = draw(&mut gui).join("\n");
        assert!(text.contains(&t!("gui.srv.act_remove").to_string()), "{text}");
        handle_key(&mut gui, KeyEvent::from(KeyCode::Char('x')));
        assert_eq!(gui.servers.confirm.as_deref(), Some("http://office.local:3000"));
        gui.act(Act::SrvConfirm(false));

        // Editing the bundled entry: the URL field is locked and skipped.
        gui.act(Act::SrvRow(0));
        handle_key(&mut gui, KeyEvent::from(KeyCode::Char('e')));
        let form = gui.servers.form.as_ref().expect("the edit form opened");
        assert!(form.locked_url);
        assert_eq!(form.focus, 1, "the cursor starts past the address");
        gui.act(Act::FormFocus(0));
        handle_key(&mut gui, KeyEvent::from(KeyCode::Char('z')));
        let form = gui.servers.form.as_ref().unwrap();
        assert_eq!(form.server, "http://attic.local:3000", "typing never reaches the address");
        assert_eq!(form.username, "paulz", "the letter went to the field that can take it");
    }

    #[test]
    fn federated_peers_list_under_their_parent_and_switch_through_it() {
        let _en = english();
        use super::super::SETTINGS_NAV;
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        // Contract clauses 12, 24, 25 and 27.
        let scratch = Scratch::new("gui-peers");
        let _ = &scratch;
        let mut gui = two_server_gui();
        gui.config.servers.push(ServerEntry {
            url: config::peer_identity("http://attic.local:3000", 3),
            peer: Some(config::PeerEntry {
                parent: "http://attic.local:3000".into(),
                id: 3,
                name: "Paul's NAS".into(),
                missing: false,
                hidden: false,
            }),
            ..Default::default()
        });
        gui.config_ok = true;
        config::save(&gui.config).unwrap();
        gui.queue_open = false;
        gui.active = SETTINGS_NAV;
        open_room(&mut gui);

        // The room seats the peer under its parent, named through it.
        let rows = draw(&mut gui);
        let attic = rows
            .iter()
            .enumerate()
            .skip(1) // the header names the session too
            .find(|(_, r)| r.contains("attic.local:3000"))
            .map(|(i, _)| i)
            .expect("the parent row");
        assert!(rows[attic + 1].contains("Paul's NAS"), "the peer sits under its parent: {rows:?}");
        assert!(rows[attic + 1].contains("via http://attic.local"), "{}", rows[attic + 1]);
        gui.act(Act::SrvRow(1)); // display position: the peer
        let text = draw(&mut gui).join("\n");
        assert!(text.contains(&t!("gui.srv.act_hide").to_string()), "a listed peer can be parked: {text}");
        assert!(!text.contains(&t!("gui.srv.act_edit").to_string()), "and has nothing to edit");
        assert!(!text.contains(&t!("gui.srv.act_remove").to_string()), "and cannot be removed");

        // Enter switches through the parent: the parent's address and
        // credentials, the peer's own identity and id.
        handle_key(&mut gui, KeyEvent::from(KeyCode::Enter));
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::Connect { server, peer: Some(3), .. }) if server == "http://attic.local:3000"
            )),
            "{:?}",
            gui.pending
        );
        assert_eq!(gui.app.session.server_id, config::peer_identity("http://attic.local:3000", 3));
        assert_eq!(gui.app.session.peer, Some(("http://attic.local:3000".into(), 3)));
        assert_eq!(gui.app.session.username.as_deref(), Some("paul"), "the parent's sign-in");

        // The dropdown lists it grouped; a parked peer leaves the dropdown
        // and the room hands the browser back to the parent. The room is
        // closed for these looks so the screen holds only the dropdown.
        gui.app.connected = true;
        gui.settings_room = None;
        gui.servers.drop_open = true;
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Paul's NAS"), "{text}");
        gui.servers.drop_open = false;
        gui.pending.clear();
        let peer_url = config::peer_identity("http://attic.local:3000", 3);
        let peer_at = |gui: &Gui| gui.config.servers.iter().position(|e| e.url == peer_url).expect("the peer");
        let at = peer_at(&gui);
        gui.act(Act::SrvHide(gui.config.servers[at].url.clone()));
        // The session save reorders the list by recency; find it again.
        let at = peer_at(&gui);
        assert!(gui.config.servers[at].peer.as_ref().unwrap().hidden);
        assert_eq!(gui.app.session.server_id, "http://attic.local:3000", "browsing the parent again");
        gui.servers.drop_open = true;
        let text = draw(&mut gui).join("\n");
        assert!(!text.contains("Paul's NAS"), "parked peers are not offered: {text}");
        gui.servers.drop_open = false;
        open_room(&mut gui);

        // x on a listed peer asks nothing; once missing, x means Forget.
        let at = peer_at(&gui);
        gui.config.servers[at].peer.as_mut().unwrap().hidden = false;
        let row = order(&gui).iter().position(|&i| i == at).unwrap();
        gui.act(Act::SrvRow(row));
        handle_key(&mut gui, KeyEvent::from(KeyCode::Char('x')));
        assert!(gui.servers.confirm.is_none());
        gui.config.servers[at].peer.as_mut().unwrap().missing = true;
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("no longer shared by"), "{text}");
        handle_key(&mut gui, KeyEvent::from(KeyCode::Char('x')));
        assert_eq!(gui.servers.confirm.as_ref(), Some(&gui.config.servers[at].url));
        answer_yes(&mut gui);
        assert_eq!(gui.config.servers.len(), 2, "forgotten");
    }

    #[test]
    fn the_qr_modal_carries_the_pairing_code_both_ways() {
        let scratch = Scratch::new("gui-qr");
        let _ = &scratch;
        let mut config = Config::default();
        config.servers = vec![entry("mstream+iroh://endpointabcdef123456", None)];
        config::save(&config).unwrap();
        let mut credentials = config::Credentials::default();
        config::store_pairing(
            &mut credentials,
            "mstream+iroh://endpointabcdef123456",
            Some("mstr1:thecode".into()),
        );
        config::save_credentials(&credentials).unwrap();

        let mut gui = Gui::new(config, true, App::new(None, None, None));
        open_qr(&mut gui, 0);
        let qr = gui.servers.qr.as_ref().expect("the modal opened");
        assert_eq!(qr.code, "mstr1:thecode");
        assert!(!qr.lines.is_empty(), "the half-block rendering rides along");
        assert!(qr.art.is_some(), "and the pixel one");

        gui.active = super::super::SETTINGS_NAV;
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("mstr1:thecode"), "the code itself is on screen to copy");

        // No stored code: the modal refuses with words, not a blank square.
        let mut credentials = config::load_credentials().unwrap();
        config::store_pairing(&mut credentials, "mstream+iroh://endpointabcdef123456", None);
        config::save_credentials(&credentials).unwrap();
        gui.servers.qr = None;
        open_qr(&mut gui, 0);
        assert!(gui.servers.qr.is_none());
        assert!(gui.note.as_ref().is_some_and(|(_, is_err)| *is_err));
    }

    /// Whatever failed while a code's form was up let go of the code: a
    /// password typed wrong at its own server's sign-in, or a folder of the
    /// server still browsed. With the right password the server opened, and
    /// was gone from the list with the next launch; or its tunnel had been
    /// let go as well, and every press failed. The code is the form's until
    /// that is closed.
    #[test]
    fn a_pasted_code_lasts_as_long_as_its_form() {
        let _en = english();
        let scratch = Scratch::new("gui-pasted-code");
        let _ = &scratch;
        let (code, id) = (crate::quickconnect::testing::sample_code(), crate::quickconnect::testing::sample_id());
        let pasted = || {
            let mut gui = two_server_gui();
            gui.app.session.self_signed = true;
            open_add(&mut gui);
            gui.act(Act::FormMethod(1));
            gui.servers.form.as_mut().unwrap().code = code.clone();
            submit_form(&mut gui);
            gui
        };
        let held = |gui: &Gui| (gui.servers.pending_code.clone(), gui.servers.pending_dial.clone(), gui.app.tunnel_hold.clone());
        let kept = (Some(code.clone()), Some(id.clone()), Some(id.clone()));
        let fails = |gui: &mut Gui, why: &str| code_hears(gui, failed(&id, why));
        let answer = |server: &str, id: &str| {
            let (server, id, token) = (server.to_string(), id.to_string(), Some("jwt".to_string()));
            Event::Connected { server, id, username: Some("paul".into()), token, ping: Box::default() }
        };

        // Its server does not answer: the form can be sent again.
        let mut gui = pasted();
        fails(&mut gui, "no answer");
        let form = gui.servers.form.as_ref().unwrap();
        assert_eq!((form.submitting, form.error.as_deref()), (false, Some("no answer")));
        assert_eq!(held(&gui), kept);
        // Its server asks for a sign-in.
        deliver(&mut gui, Event::TunnelUp { id: id.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
        code_hears(&mut gui, Event::NeedsLogin { server: BRIDGE.into(), id: id.clone(), token: None });
        for password in ["wrong", "right"] {
            for other in other_failures() {
                deliver(&mut gui, other);
            }
            deliver(&mut gui, answer(ATTIC, ATTIC));
            let form = gui.servers.form.as_mut().expect("none of it was for this form");
            assert!(form.signs_in() && !form.submitting);
            (form.username, form.password) = ("paul".into(), password.into());
            gui.pending.clear();
            submit_form(&mut gui);
            let at_its_tunnel = |ask: &ApiCmd| matches!(ask, ApiCmd::Login { identity, local_token: Some(_), .. } if *identity == id);
            assert!(code_asks(&gui).iter().any(at_its_tunnel), "{password}: {:?}", gui.pending);
            assert!(gui.app.session.self_signed, "attic's trust is attic's");
            if password == "wrong" {
                fails(&mut gui, "login failed");
                assert_eq!(gui.servers.form.as_ref().unwrap().error.as_deref(), Some("login failed"));
                assert_eq!(held(&gui), kept);
            }
        }
        code_hears(&mut gui, answer(BRIDGE, &id));
        assert_eq!(gui.app.session.tunnel_code.as_ref(), Some(&code));
        assert_eq!(held(&gui), (None, None, None));
        assert!(gui.servers.form.is_none() && gui.note.is_none(), "{:?}", gui.note);

        // Set free by its server's failure, Back lets go of it as Cancel
        // does. So does a server found on the network that is picked instead.
        let found = || crate::discovery::DiscoveredServer { name: "Loft".into(), base_url: "http://loft.local".into(), version: None, quick_connect: false };
        for (leaves, stage) in [(Act::FormBack, FormStage::Choosing), (Act::FormPick(0), FormStage::Direct)] {
            let mut gui = pasted();
            gui.servers.form.as_mut().unwrap().found = vec![found()];
            fails(&mut gui, "no answer");
            assert_eq!(held(&gui), kept, "{stage:?}");
            gui.act(leaves);
            assert_eq!(held(&gui), (None, None, None), "{stage:?}");
            let form = gui.servers.form.as_ref().unwrap();
            assert!(form.stage == stage && !form.submitting, "{stage:?}");
        }
    }

    /// A pasted code that is being dialled, and its server's identity.
    fn dialling() -> (Gui, String) {
        let id = crate::quickconnect::testing::sample_id();
        let mut gui = two_server_gui();
        paste_and_dial(&mut gui);
        assert!(gui.servers.sending() && gui.app.tunnel_targets().contains(&id));
        (gui, id)
    }

    fn paste_and_dial(gui: &mut Gui) {
        open_add(gui);
        gui.act(Act::FormMethod(1));
        gui.servers.form.as_mut().unwrap().code = crate::quickconnect::testing::sample_code();
        gui.act(Act::FormSubmit);
    }

    /// Nothing of a dial is left: not the code, nor the hold on its tunnel.
    fn let_go(gui: &Gui, id: &str) -> bool {
        gui.servers.pending_code.is_none() && gui.servers.pending_dial.is_none() && !gui.app.tunnel_targets().contains(id)
    }

    /// A code called off once its tunnel was up opened its server all the
    /// same, over the one that was browsed; called off with the password on
    /// its way it did that too, and was saved with its token and without its
    /// code. Its answer is nobody's now, whatever it says and however late, and
    /// also where a code was pasted since, that same one again or not: this
    /// waits for its own.
    #[test]
    fn a_code_called_off_opens_nothing_whatever_its_server_answers() {
        let _en = english();
        let _scratch = Scratch::new("gui-dial-called-off");
        let up = |id: &str| Event::TunnelUp { id: id.into(), local_url: BRIDGE.into(), local_token: "lt".into() };
        let answers: [fn(&str) -> Event; 3] = [
            |id| {
                let (username, token) = (Some("ann".to_string()), Some("ann's".to_string()));
                Event::Connected { server: BRIDGE.into(), id: id.into(), username, token, ping: Box::default() }
            },
            |id| failed(id, "no answer"),
            |id| Event::NeedsLogin { server: BRIDGE.into(), id: id.into(), token: None },
        ];
        for (signing_in, again) in [(false, false), (false, true), (true, false), (true, true)] {
            for answer in answers {
                let (mut gui, id) = dialling();
                config::save(&gui.config).unwrap();
                deliver(&mut gui, up(&id));
                if signing_in {
                    code_hears(&mut gui, Event::NeedsLogin { server: BRIDGE.into(), id: id.clone(), token: None });
                    let form = gui.servers.form.as_mut().unwrap();
                    (form.username, form.password) = ("ann".into(), "pw".into());
                    gui.act(Act::FormSubmit);
                }
                assert!(gui.servers.sending());
                let dial = gui.servers.dials;
                gui.act(Act::FormCancel);
                assert!(let_go(&gui, &id));
                if again {
                    paste_and_dial(&mut gui);
                    deliver(&mut gui, up(&id));
                }
                gui.pending.clear();
                let what = format!("signing in: {signing_in}, pasted again: {again}, {:?}", answer(&id));
                let before = (gui.app.session.server_id.clone(), gui.app.session.server.clone());
                for _ in 0..2 {
                    assert!(!observe(&mut gui, &Event::Dialled { dial, answer: Box::new(answer(&id)) }), "{what}");
                }
                assert_eq!((gui.app.session.server_id.clone(), gui.app.session.server.clone()), before, "{what}");
                assert!(gui.app.connected && gui.app.session.tunnel_code.is_none() && gui.pending.is_empty(), "{what}");
                assert_eq!((gui.servers.sending(), gui.servers.pending_dial.is_some()), (again, again), "{what}");
                assert!(gui.servers.form.as_ref().is_none_or(|form| form.error.is_none() && !form.signs_in()), "{what}");
            }
        }
        // The session is on its way there itself, and gets there: the one is
        // told nothing of what the other is.
        let (mut gui, id) = dialling();
        config::save(&gui.config).unwrap();
        deliver(&mut gui, up(&id));
        gui.app.session.server_id = id.clone();
        (gui.app.connected, gui.app.connecting) = (false, true);
        gui.act(Act::FormCancel);
        for answer in answers {
            code_hears(&mut gui, answer(&id));
            assert!(gui.app.connecting && gui.app.message.is_none() && gui.servers.form.is_none(), "{:?}", answer(&id));
        }
        let its_own = Event::Connected { server: BRIDGE.into(), id: id.clone(), username: None, token: Some("jwt".into()), ping: Box::default() };
        deliver(&mut gui, its_own);
        assert!(gui.app.connected && gui.app.session.server_id == id);
    }

    /// A code pasted while a connected server of its own is browsed: the
    /// sign-in is made for that one, and its answer names it. The code is
    /// saved under the server it leads to, with that server's token. Where
    /// that asked for no account the code was not saved at all; and the token
    /// in hand is then a guest's of the connected server, which is nobody's to
    /// save.
    #[test]
    fn a_code_that_comes_back_as_a_connected_server_is_saved_under_its_own() {
        let _en = english();
        let _scratch = Scratch::new("gui-dial-as-a-peer");
        let (code, barn) = crate::quickconnect::testing::code_for(1);
        let shed = config::peer_identity(&barn, 7);
        for public in [false, true] {
            let mut config = Config { servers: vec![entry(&barn, Some("paul")), entry(&shed, None)], ..Default::default() };
            config.servers[1].peer = Some(config::PeerEntry { parent: barn.clone(), id: 7, name: "Shed".into(), missing: false, hidden: false });
            config::save(&config).unwrap();
            let mut credentials = config::Credentials::default();
            config::store_pairing(&mut credentials, &barn, Some("mstr1:old".into()));
            config::store_token(&mut credentials, &barn, Some("old".into()));
            config::save_credentials(&credentials).unwrap();
            let mut gui = Gui::new(config, true, App::new(None, None, None));
            super::super::refresh_book(&mut gui);
            gui.app.connected = true;
            let session = &mut gui.app.session;
            (session.server, session.server_id, session.peer) = ("http://127.0.0.1:7000".into(), shed.clone(), Some((barn.clone(), 7)));
            (session.token, session.tunnel_code) = (Some("guest-T1".into()), Some("mstr1:old".into()));

            open_add(&mut gui);
            gui.act(Act::FormMethod(1));
            gui.servers.form.as_mut().unwrap().code = code.clone();
            gui.act(Act::FormSubmit);
            deliver(&mut gui, Event::TunnelUp { id: barn.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
            code_hears(&mut gui, Event::NeedsLogin { server: BRIDGE.into(), id: barn.clone(), token: None });
            let form = gui.servers.form.as_mut().expect("its sign-in");
            (form.password, form.public) = ("pw".into(), public);
            gui.act(Act::FormSubmit);
            gui.pending.clear();
            let given = |what: &str| (!public).then(|| what.to_string());
            let (server, id, username, token) = (BRIDGE.to_string(), shed.clone(), given("paul"), given("new"));
            code_hears(&mut gui, Event::Connected { server, id, username, token, ping: Box::default() });
            assert_eq!(gui.app.session.server_id, shed, "public: {public}");

            assert!(gui.pending.contains(&Effect::SaveSession), "public: {public}");
            crate::tui::save_login(&gui.app).unwrap();
            let credentials = config::load_credentials().unwrap();
            assert_eq!(config::pairing_for(&credentials, &barn), Some(code.clone()), "public: {public}");
            let own = if public { "old" } else { "new" };
            assert_eq!(config::token_for(&credentials, &barn).as_deref(), Some(own), "public: {public}");
            assert!(config::pairing_for(&credentials, &shed).is_none() && config::token_for(&credentials, &shed).is_none());
        }
    }

    /// The servers' dialogs stood over one another, and the one that had the
    /// keys was not the one that was drawn: with the question before a
    /// removal under a form, a "y" typed in the address was its Yes.
    #[test]
    fn one_of_the_servers_dialogs_is_up_at_a_time() {
        let _en = english();
        type Opens = fn(&mut Gui);
        let openers: [(&str, Opens); 4] = [
            ("add", open_add),
            ("edit", |gui| open_edit(gui, 1)),
            ("remove", |gui| ask_to_remove(gui, 1)),
            ("code", |gui| {
                let qr = Qr { code: "mstr1:c".into(), lines: Vec::new(), art: None, label: "barn".into() };
                show(gui, Dialog::Qr(qr));
            }),
        ];
        for (next, opens_next) in openers {
            let alone = (matches!(next, "add" | "edit"), next == "remove", next == "code");
            let up = |gui: &Gui| (gui.servers.form.is_some(), gui.servers.confirm.is_some(), gui.servers.qr.is_some());
            for (first, opens) in openers {
                let mut gui = two_server_gui();
                gui.servers.drop_open = true;
                opens(&mut gui);
                assert!(!gui.servers.drop_open, "{first}: the menu under it");
                opens_next(&mut gui);
                assert_eq!(up(&gui), alone, "{first}, then {next}");
            }
            // A code being dialled is let go of, as by Cancel.
            let (mut gui, id) = dialling();
            opens_next(&mut gui);
            assert!(up(&gui) == alone && let_go(&gui, &id), "a dial, then {next}");
        }
        let mut gui = two_server_gui();
        ask_to_remove(&mut gui, 1);
        open_add(&mut gui);
        gui.act(Act::FormMethod(0));
        handle_key(&mut gui, ratatui::crossterm::event::KeyEvent::from(ratatui::crossterm::event::KeyCode::Char('y')));
        assert_eq!(gui.servers.form.as_ref().map(|f| f.server.as_str()), Some("y"));
    }

    /// Back was live while an answer was waited for, and so were the boxes,
    /// the fields and the found servers, under the pointer: a press changed
    /// what the form said it had sent, or let go of a dial in passing. And
    /// Esc did nothing at a sign-in whose server never answered. Of what works
    /// no longer all lit up still, and the field that had the cursor kept its
    /// look and its caret, by which an input method stayed on.
    #[test]
    fn while_a_form_is_sent_only_cancel_works() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        use ratatui::layout::Position;
        let _en = english();
        type Raised = fn() -> Gui;
        let forms: [(&str, Raised); 3] = [
            ("an Add", || {
                let mut gui = two_server_gui();
                open_add(&mut gui);
                let form = gui.servers.form.as_mut().unwrap();
                (form.stage, form.server, form.submitting) = (FormStage::Direct, "http://barn.local:3000".into(), true);
                gui
            }),
            ("a dial", || dialling().0),
            ("a sign-in", || {
                let mut gui = two_server_gui();
                gui.app.connected = false;
                deliver(&mut gui, Event::NeedsLogin { server: ATTIC.into(), id: ATTIC.into(), token: None });
                gui.servers.form.as_mut().unwrap().password = "pw".into();
                gui.act(Act::FormSubmit);
                gui
            }),
        ];
        // What a press on the words `of` a button does.
        let on = |gui: &mut Gui, of: &str| {
            let rows = draw(gui);
            let at = rows.iter().zip(0..).find_map(|(row, y)| {
                let before = row.find(&format!("  {of}  "))?;
                Some(Position { x: row[..before].chars().count() as u16 + 2, y })
            });
            at.and_then(|at| gui.ui.hit(at))
        };
        let drawn = |gui: &mut Gui| {
            let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
            terminal.draw(|frame| super::super::render(frame, gui)).unwrap();
            terminal.backend().buffer().clone()
        };
        for (what, form) in forms {
            let mut gui = form();
            let found = crate::discovery::DiscoveredServer { name: "Loft".into(), base_url: "http://loft.local".into(), version: None, quick_connect: false };
            gui.servers.form.as_mut().unwrap().found = vec![found];
            gui.pending.clear();
            let looks = |gui: &Gui| {
                let form = gui.servers.form.as_ref();
                form.map(|f| (f.stage, f.focus, f.row, f.public, f.self_signed, f.server.clone(), f.code.clone(), f.submitting))
            };
            let sent = looks(&gui);
            assert!(gui.servers.sending(), "{what}");
            for act in [Act::FormFocus(0), Act::FormToggle(3), Act::FormToggle(4), Act::FormMethod(0), Act::FormMethod(1), Act::FormPick(0), Act::FormBack, Act::FormSubmit] {
                gui.act(act.clone());
                assert_eq!(looks(&gui), sent, "{what}, {act:?}");
            }
            for code in [KeyCode::Down, KeyCode::Tab, KeyCode::Char(' '), KeyCode::Char('x'), KeyCode::Backspace, KeyCode::Enter] {
                handle_key(&mut gui, KeyEvent::from(code));
                assert_eq!(looks(&gui), sent, "{what}, {code:?}");
            }
            assert!(gui.pending.is_empty(), "{what}: {:?}", gui.pending);
            // The first cell of all that can be pressed in it before it is sent.
            gui.servers.form.as_mut().unwrap().submitting = false;
            drawn(&mut gui);
            let its = gui.ui.clicks.iter().skip_while(|(_, act)| *act != Act::Guard);
            let places: Vec<(Act, Position)> = its.map(|(at, act)| (act.clone(), Position { x: at.x, y: at.y })).collect();
            assert!(places.len() > 4, "{what}: {places:?}");
            gui.servers.form.as_mut().unwrap().submitting = true;
            let still = drawn(&mut gui);
            assert!(gui.ui.caret_at().is_none(), "{what}: a field has the caret");
            for (act, at) in places {
                gui.ui.pointer = Some(at);
                let (lit, hit) = (drawn(&mut gui) != still, gui.ui.hit(at));
                let right = matches!((lit, &hit), (true, Some(Act::FormCancel)) | (false, Some(Act::Guard)));
                assert!(right, "{what}, where {act:?} was: lit {lit}, {hit:?}");
            }
            gui.ui.pointer = None;
            for (focus, row) in [(0, 0), (2, 1), (4, 1)] {
                let form = gui.servers.form.as_mut().unwrap();
                (form.focus, form.row) = (focus, row);
                assert!(drawn(&mut gui) == still, "{what}: the cursor shows, on {focus} or in row {row}");
            }
            assert_eq!((on(&mut gui, "Cancel"), on(&mut gui, "Back")), (Some(Act::FormCancel), None), "{what}");
            handle_key(&mut gui, KeyEvent::from(KeyCode::Esc));
            assert!(gui.servers.form.is_none() && let_go(&gui, &crate::quickconnect::testing::sample_id()), "{what}: Esc");
        }
        // Answered, there is a page to go back to again.
        let (mut gui, id) = dialling();
        deliver(&mut gui, Event::TunnelFailed { id, rejected: false, why: "no answer".into() });
        assert_eq!((on(&mut gui, "Back"), on(&mut gui, "Cancel")), (Some(Act::FormBack), None));
    }

    /// An address being typed was gone as any server answered, the one the
    /// player starts on for instance.
    #[test]
    fn an_add_form_stays_open_whoever_answers() {
        let _en = english();
        let scratch = Scratch::new("gui-add-stays");
        let _ = &scratch;
        let mut gui = two_server_gui();
        open_add(&mut gui);
        gui.act(Act::FormMethod(0));
        gui.servers.form.as_mut().unwrap().server = "http://loft.local".into();
        deliver(&mut gui, Event::Connected { server: ATTIC.into(), id: ATTIC.into(), username: None, token: None, ping: Box::default() });
        assert_eq!(gui.servers.form.as_ref().map(|f| f.server.as_str()), Some("http://loft.local"));
    }

    /// A tunnel that will not come up ends the wait of the switch that is for
    /// it. Any other's did too, and where the server picked asked for a
    /// sign-in after that, no form opened. It is dialled again by itself, and
    /// Try again pressed meanwhile waited for nothing, and said nothing.
    #[test]
    fn only_its_own_tunnel_ends_a_switchs_wait() {
        let _en = english();
        let scratch = Scratch::new("gui-switch-tunnel");
        let _ = &scratch;
        let (code, barn) = crate::quickconnect::testing::code_for(1);
        let config = Config { servers: vec![entry(&barn, None)], ..Default::default() };
        config::save(&config).unwrap();
        let mut credentials = config::Credentials::default();
        config::store_pairing(&mut credentials, &barn, Some(code));
        config::save_credentials(&credentials).unwrap();
        let mut gui = Gui::new(config, true, App::new(None, None, None));
        switch_to(&mut gui, 0);
        for (id, waits) in [(crate::quickconnect::testing::sample_id(), true), (barn.clone(), false)] {
            deliver(&mut gui, Event::TunnelFailed { id, rejected: false, why: "no answer".into() });
            assert_eq!((gui.servers.switching.is_some(), gui.app.connecting), (waits, waits));
        }
        gui.app.tunnels.insert(barn.clone(), crate::tui::app::TunnelState::Dialling);
        assert!(gui.note.is_none());
        gui.pending.clear();
        gui.act(Act::SrvRetry);
        assert_eq!((gui.servers.switching.as_ref(), gui.app.connecting, gui.note.is_some()), (Some(&barn), true, true));
        assert!(gui.pending.is_empty(), "the dial that is out is the one waited for: {:?}", gui.pending);
    }

    /// The server the player starts on, its token run out: it was said to be
    /// offline, and the form came with Try again alone. For a peer it is the
    /// parent that asks: its account stands in the form, and the trust its
    /// certificate has, without which the sign-in failed. It is the server
    /// that asked: what is typed goes to no other address.
    #[test]
    fn a_sign_in_asked_for_as_the_player_starts_opens_the_form() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        let _en = english();
        let scratch = Scratch::new("gui-sign-in-at-start");
        let _ = &scratch;
        for peer in [None, Some(3)] {
            let mut gui = two_server_gui();
            gui.config.servers[0].self_signed = true;
            gui.app.connected = false;
            let id = peer.map_or(ATTIC.to_string(), |row| config::peer_identity(ATTIC, row));
            gui.app.session.server_id = id.clone();
            gui.app.session.peer = peer.map(|row| (ATTIC.to_string(), row));
            let asks = || Event::NeedsLogin { server: ATTIC.into(), id: id.clone(), token: None };
            deliver(&mut gui, asks());
            let form = gui.servers.form.as_ref().expect("the form");
            assert_eq!((form.server.as_str(), form.username.as_str(), form.self_signed), (ATTIC, "paul", true), "{peer:?}");
            gui.act(Act::FormFocus(0));
            handle_key(&mut gui, KeyEvent::from(KeyCode::Char('a')));
            let form = gui.servers.form.as_ref().unwrap();
            assert_eq!((form.server.as_str(), form.username.as_str()), (ATTIC, "paula"), "{peer:?}");
            // Its note stood on once it was signed in to, before all others.
            assert!(gui.note.is_some());
            let (server, username, token) = (ATTIC.to_string(), Some("paula".into()), Some("new".into()));
            deliver(&mut gui, Event::Connected { server, id: id.clone(), username, token, ping: Box::default() });
            assert!(gui.app.connected && gui.servers.form.is_none() && gui.note.is_none(), "{peer:?}: {:?}", gui.note);
        }
    }

    /// A sign-in takes the place of no form that is being filled in, and
    /// opens over no question: the keys went on to that, and a "y" in the
    /// name was its Yes. It waits, by a switch, by Try again or where the
    /// session had run out; the line at the bottom says so, in the place of
    /// "reaching…"; and it opens as what was up is closed. It took a press on
    /// Try again before, and nothing said what for.
    #[test]
    fn a_sign_in_waits_for_what_is_open() {
        let _en = english();
        let open_remove = |gui: &mut Gui| {
            gui.act(Act::SrvRemove(gui.config.servers[1].url.clone()));
        };
        let open_code = |gui: &mut Gui| {
            gui.servers.qr = Some(Qr { code: "mstr1:c".into(), lines: Vec::new(), art: None, label: "barn".into() });
        };
        type Opens = fn(&mut Gui);
        let cases: [(&str, Opens, Act); 4] = [
            ("add", open_add, Act::FormCancel),
            ("remove", open_remove, Act::SrvConfirm(false)),
            ("code", open_code, Act::QrClose),
            ("menu", |gui| gui.servers.drop_open = true, Act::SrvCloseDrop),
        ];
        for (what, open, close) in cases {
            for ran_out in [false, true] {
                let what = format!("{what}, ran out: {ran_out}");
                let mut gui = two_server_gui();
                gui.app.connected = ran_out;
                gui.servers.switching = (!ran_out).then(|| ATTIC.to_string());
                gui.note = Some(("reaching attic.local…".into(), false));
                open(&mut gui);
                deliver(&mut gui, if ran_out { Event::Unauthorized { token: None } } else { attics() });
                assert!(gui.servers.modal_open() || gui.servers.drop_open, "{what}");
                assert!(!signs_in_at(&gui, ATTIC) && !gui.app.connected && gui.servers.switching.is_none(), "{what}");
                assert_eq!(said(&gui), Some("this server needs a sign-in"), "{what}");
                gui.act(close.clone());
                assert!(settle(&mut gui) && !signs_in_at(&gui, ATTIC), "{what}: a frame without it first");
                assert!(settle(&mut gui) && signs_in_at(&gui, ATTIC) && !gui.servers.drop_open, "{what}");
                assert!(!settle(&mut gui), "{what}: once");
            }
        }
    }

    /// attic asks for a sign-in, to a Connect without a token.
    fn attics() -> Event {
        Event::NeedsLogin { server: ATTIC.into(), id: ATTIC.into(), token: None }
    }

    /// The sign-in that waits is let go of with what asked for it: another
    /// server is picked, this one is asked again, or let the session in, or
    /// was taken off the list from the very window that held the form back.
    /// It would come up for a server that was left.
    #[test]
    fn a_sign_in_that_waits_goes_with_what_asked_for_it() {
        let _en = english();
        let scratch = Scratch::new("gui-owed-sign-in");
        let _ = &scratch;
        type Does = fn(&mut Gui);
        let ways: [(&str, Does); 4] = [
            ("another is picked", |gui| switch_to(gui, 1)),
            ("tried again", |gui| {
                gui.act(Act::SrvRetry);
            }),
            ("it lets the session in", |gui| {
                let (server, id) = (ATTIC.to_string(), ATTIC.to_string());
                deliver(gui, Event::Connected { server, id, username: None, token: None, ping: Box::default() });
            }),
            ("removed", |gui| {
                gui.act(Act::SrvRemove(ATTIC.into()));
                answer_yes(gui);
            }),
        ];
        for (what, way) in ways {
            let mut gui = two_server_gui();
            config::save(&gui.config).unwrap();
            gui.config_ok = true;
            gui.app.connected = false;
            open_add(&mut gui);
            deliver(&mut gui, attics());
            assert!(gui.servers.owed.is_some(), "{what}");
            gui.act(Act::FormCancel);
            way(&mut gui);
            settle(&mut gui);
            assert!(gui.servers.form.is_none() && gui.servers.owed.is_none(), "{what}");
            // Nor does the App ask for it, whose words come out as the shell's go.
            let asks = |words: Option<&str>| words == Some("this server needs a sign-in");
            assert!(!asks(said(&gui)) && !asks(gui.app.message.as_ref().map(|said| said.text.as_str())), "{what}");
        }
    }

    /// A session can run out behind the sign-in that a pasted code of its very
    /// server has asked for. Put away, that came up again by itself.
    #[test]
    fn a_form_put_away_takes_the_one_that_waits_for_the_same_account() {
        let _en = english();
        let _scratch = Scratch::new("gui-owed-behind");
        let (mut gui, id) = dialling();
        gui.app.session.server_id = id.clone();
        deliver(&mut gui, Event::TunnelUp { id: id.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
        code_hears(&mut gui, Event::NeedsLogin { server: BRIDGE.into(), id: id.clone(), token: None });
        deliver(&mut gui, Event::Unauthorized { token: None });
        assert!(gui.servers.owed.is_some() && signs_in_at(&gui, &id) && !gui.app.connected);
        gui.act(Act::FormCancel);
        for _ in 0..2 {
            settle(&mut gui);
        }
        assert!(gui.servers.form.is_none() && gui.servers.owed.is_none());
    }

    /// The line at the bottom cut these short in half of the languages. The
    /// second is a warning there, its "! " in the same cells.
    #[test]
    fn what_the_line_says_of_a_sign_in_is_whole_in_every_language() {
        let Some(code) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
        let room = usize::from(super::super::bar::note_width(super::super::MIN_W));
        for words in [t!("gui.srv.sign_in").to_string(), crate::kit::warned(&t!("gui.srv.removed_not_signin"))] {
            assert!(crate::kit::width(&words) <= room, "{code}: {words}");
        }
    }

    /// A code on its way takes no letters, and its field showed a caret.
    #[test]
    fn a_code_shows_its_caret_until_it_is_dialled() {
        let _en = english();
        for (dialled, mut gui) in [(false, two_server_gui()), (true, dialling().0)] {
            if !dialled {
                open_add(&mut gui);
                gui.act(Act::FormMethod(1));
            }
            draw(&mut gui);
            assert_eq!(gui.ui.caret_at().is_none(), dialled, "dialled: {dialled}");
        }
    }

    /// What is typed as a password stands on no row, waits to go out as what
    /// it is, and is in nothing of that which can be printed.
    #[test]
    fn a_password_is_shown_nowhere() {
        let _en = english();
        let word = "correct-horse-7";
        let (mut gui, id) = dialling();
        deliver(&mut gui, Event::TunnelUp { id: id.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
        code_hears(&mut gui, Event::NeedsLogin { server: BRIDGE.into(), id: id.clone(), token: None });
        let form = gui.servers.form.as_mut().unwrap();
        (form.username, form.password) = ("ann".into(), word.into());
        gui.act(Act::FormFocus(2));
        assert!(!draw(&mut gui).join("\n").contains(word), "typed");
        gui.act(Act::FormSubmit);
        assert!(code_asks(&gui).iter().any(|ask| matches!(ask, ApiCmd::Login { password, .. } if password.reveal() == word)));
        assert!(!format!("{:?}", gui.pending).contains(word), "waiting");
        assert!(!draw(&mut gui).join("\n").contains(word), "sent");
        code_hears(&mut gui, failed(&id, "login failed"));
        assert!(!draw(&mut gui).join("\n").contains(word) && gui.servers.form.as_ref().unwrap().password.is_empty(), "refused");
    }

    /// A server taken off the list as it was being reached, or a peer of it,
    /// brought its sign-in form up, and so did one whose form had just been
    /// put away. Try again asks for any of them.
    #[test]
    fn a_sign_in_nobody_waits_for_opens_no_form() {
        let _en = english();
        let scratch = Scratch::new("gui-sign-in-unwanted");
        let _ = &scratch;
        let (own, peer) = (ATTIC.to_string(), config::peer_identity(ATTIC, 3));
        let cases = [
            (true, false, &own),
            (true, false, &peer),
            (true, true, &own),
            (true, true, &peer),
            (false, false, &own),
            // An older ask failed while the form's was out.
            (false, true, &own),
        ];
        for (removed, other, id) in cases {
            let what = format!("{id}, removed: {removed}, the other way: {other}");
            let ran_out = removed && other;
            let asks = || Event::NeedsLogin { server: ATTIC.into(), id: id.clone(), token: None };
            let mut gui = two_server_gui();
            gui.app.connected = ran_out;
            gui.app.session.server_id = id.clone();
            gui.app.session.peer = config::peer_identity_parts(id).map(|(peer, parent)| (parent.into(), peer));
            gui.servers.switching = (!ran_out).then(|| id.clone());
            config::save(&gui.config).unwrap();
            gui.config_ok = true;
            if removed {
                gui.act(Act::SrvRemove(gui.config.servers[0].url.clone()));
                answer_yes(&mut gui);
                assert_eq!(gui.config.servers.len(), 1);
            } else {
                deliver(&mut gui, asks());
                gui.act(Act::FormToggle(4));
                gui.act(Act::FormSubmit);
                assert!(gui.servers.form.as_ref().is_some_and(|f| f.submitting));
                if other {
                    deliver(&mut gui, failed(id, "no answer"));
                }
                gui.act(Act::FormCancel);
            }
            deliver(&mut gui, if ran_out { Event::Unauthorized { token: None } } else { asks() });
            assert!(gui.servers.form.is_none() && !gui.app.connected, "{what}");
            gui.act(Act::SrvRetry);
            deliver(&mut gui, asks());
            assert!(signs_in_at(&gui, ATTIC), "{what}");
        }
    }

    /// The answer to an Add or an Edit that was called off was the next
    /// form's: its error stood there, and where it went well, all that had
    /// been typed was gone and the server was added and opened.
    #[test]
    fn the_answer_to_a_form_called_off_is_let_go_by() {
        let _en = english();
        let scratch = Scratch::new("gui-called-off");
        let _ = &scratch;
        let answer = |switch: bool, result: Result<(), String>| {
            let editing = (!switch).then(|| ATTIC.to_string());
            Outcome { url: "http://barn.local:3000".into(), username: None, token: None, self_signed: false, switch, editing, result }
        };
        for (switch, well) in [(true, true), (true, false), (false, true), (false, false)] {
            for next in [true, false] {
                let what = format!("an add: {switch}, went well: {well}, another form: {next}");
                let mut gui = two_server_gui();
                config::save(&gui.config).unwrap();
                gui.config_ok = true;
                if switch { open_add(&mut gui) } else { open_edit(&mut gui, 0) }
                let form = gui.servers.form.as_mut().unwrap();
                (form.stage, form.submitting, form.sent) = (FormStage::Direct, true, 1);
                gui.act(Act::FormCancel);
                if next {
                    open_add(&mut gui);
                    let form = gui.servers.form.as_mut().unwrap();
                    (form.stage, form.submitting, form.sent) = (FormStage::Direct, true, 2);
                    form.server = "http://shed.local:3000".into();
                }
                gui.pending.clear();
                let result = if well { Ok(()) } else { Err("could not reach server".into()) };
                gui.servers.tx.send(Reply::Add(1, Box::new(answer(switch, result)))).unwrap();
                poll(&mut gui);
                assert!(gui.pending.is_empty() && gui.config.servers.len() == 2, "{what}");
                assert_eq!(gui.config.servers[0].url, ATTIC, "{what}");
                let form = gui.servers.form.as_ref().map(|f| (f.server.as_str(), f.submitting, f.error.is_some()));
                if next {
                    assert_eq!(form, Some(("http://shed.local:3000", true, false)), "{what}");
                } else {
                    assert_eq!(form, None, "{what}");
                }
            }
        }
        // Nor one's that dials a pairing code since: the error stood under the
        // code.
        for well in [true, false] {
            let mut gui = two_server_gui();
            open_add(&mut gui);
            let form = gui.servers.form.as_mut().unwrap();
            (form.stage, form.submitting, form.sent) = (FormStage::Direct, true, 1);
            gui.act(Act::FormCancel);
            open_add(&mut gui);
            gui.act(Act::FormMethod(1));
            gui.servers.form.as_mut().unwrap().code = crate::quickconnect::testing::sample_code();
            gui.act(Act::FormSubmit);
            assert!(gui.servers.form.as_ref().is_some_and(|f| f.submitting) && gui.servers.pending_dial.is_some());
            let result = if well { Ok(()) } else { Err("could not reach server".into()) };
            gui.servers.tx.send(Reply::Add(1, Box::new(answer(true, result)))).unwrap();
            poll(&mut gui);
            assert!(gui.servers.form.as_ref().is_some_and(|f| f.submitting && f.error.is_none()), "went well: {well}");
            assert_eq!(gui.config.servers.len(), 2);
        }
        // The form's own is its own.
        for well in [true, false] {
            let mut gui = two_server_gui();
            config::save(&gui.config).unwrap();
            gui.config_ok = true;
            open_add(&mut gui);
            let form = gui.servers.form.as_mut().unwrap();
            (form.stage, form.submitting, form.sent) = (FormStage::Direct, true, 1);
            let result = if well { Ok(()) } else { Err("could not reach server".into()) };
            gui.servers.tx.send(Reply::Add(1, Box::new(answer(true, result)))).unwrap();
            poll(&mut gui);
            assert_eq!((gui.config.servers.len(), gui.servers.form.is_none()), if well { (3, true) } else { (2, false) });
            assert!(well || gui.servers.form.as_ref().is_some_and(|f| !f.submitting && f.error.is_some()));
        }
    }

    /// A server removed while the file with its sign-in could not be read
    /// was waited for still, and its form came up.
    #[test]
    fn a_server_removed_beside_its_unreadable_sign_in_is_waited_for_no_longer() {
        let _en = english();
        let scratch = Scratch::new("gui-removed-unreadable");
        let _ = &scratch;
        let mut gui = two_server_gui();
        config::save(&gui.config).unwrap();
        std::fs::write(config::credentials_path().unwrap(), "not = [toml").unwrap();
        gui.config_ok = true;
        gui.app.connected = false;
        gui.servers.switching = Some(ATTIC.into());
        gui.act(Act::SrvRemove(gui.config.servers[0].url.clone()));
        answer_yes(&mut gui);
        assert!(gui.config.servers.len() == 1 && gui.servers.switching.is_none());
        deliver(&mut gui, Event::NeedsLogin { server: ATTIC.into(), id: ATTIC.into(), token: None });
        assert!(gui.servers.form.is_none());
    }

    /// Removed while the file with the sign-ins could not be read, a server
    /// left its token and its pairing code in there, and all that was said was
    /// that some settings were not saved. The rest of it stayed as well: its
    /// songs in the queue, its rows in the book, its being the default. The
    /// file is left as it is, for the others' sign-ins are in it.
    #[test]
    fn a_server_removed_beside_an_unreadable_file_leaves_its_sign_in_and_says_so() {
        let _en = english();
        let scratch = Scratch::new("gui-removed-sign-in-stays");
        let _ = &scratch;
        let mut gui = two_server_gui();
        config::set_default_server(&mut gui.config, Some(ATTIC));
        config::save(&gui.config).unwrap();
        gui.config_ok = true;
        super::super::refresh_book(&mut gui);
        let broken = "[[token]]\nserver = \"http://attic.local:3000\"\ntoken = \"at\"\nnot = [toml";
        std::fs::write(config::credentials_path().unwrap(), broken).unwrap();
        gui.app.queue.items = vec![crate::tui::app::Queued {
            dj: None,
            origin: crate::tui::app::Origin { server: ATTIC.into(), peer: None },
            track: crate::api::types::Track { filepath: "a.mp3".into(), metadata: Default::default() },
        }];
        gui.act(Act::SrvRemove(ATTIC.into()));
        answer_yes(&mut gui);
        let note = gui.note.clone().expect("it is said");
        assert_eq!(note, ("its sign-in is still saved".to_string(), true));
        assert_eq!(std::fs::read_to_string(config::credentials_path().unwrap()).unwrap(), broken);
        assert!(gui.app.queue.items.is_empty() && !gui.app.servers.iter().any(|s| s.id == ATTIC));
        let saved = config::load().unwrap();
        assert_eq!((saved.servers.len(), saved.default_server), (1, None));
    }

    /// A form put away with its password out cost the next Try again its
    /// form: that ask ends in an error, and the one after it was taken for
    /// it. Nor does "this server needs a sign-in" stand on over all that is
    /// said next.
    #[test]
    fn a_sign_in_form_put_away_leaves_nothing_behind() {
        let _en = english();
        let scratch = Scratch::new("gui-sign-in-away");
        let _ = &scratch;
        let asks = || Event::NeedsLogin { server: ATTIC.into(), id: ATTIC.into(), token: None };
        for away in [Act::FormCancel, Act::FormBack] {
            let mut gui = two_server_gui();
            gui.app.connected = false;
            deliver(&mut gui, asks());
            assert!(gui.note.is_some());
            let sent = away == Act::FormCancel;
            if sent {
                gui.servers.form.as_mut().unwrap().password = "wrong".into();
                gui.act(Act::FormSubmit);
                assert!(gui.servers.form.as_ref().is_some_and(|f| f.submitting));
            }
            gui.act(away);
            assert!(gui.servers.form.is_none() && gui.note.is_none(), "sent: {sent}");
            gui.act(Act::SrvRetry);
            if sent {
                deliver(&mut gui, failed(ATTIC, "wrong password"));
            }
            deliver(&mut gui, asks());
            assert!(signs_in_at(&gui, ATTIC), "sent: {sent}");
        }
        // Nor does one sent without a password, once that let it in, or once
        // it failed and the server is asked again.
        for let_in in [true, false] {
            let mut gui = two_server_gui();
            gui.app.connected = false;
            deliver(&mut gui, asks());
            for act in [Act::FormToggle(4), Act::FormSubmit, Act::FormCancel] {
                gui.act(act);
            }
            if let_in {
                let (server, id) = (ATTIC.to_string(), ATTIC.to_string());
                deliver(&mut gui, Event::Connected { server, id, username: None, token: None, ping: Box::default() });
                assert!(gui.app.connected);
                gui.app.connected = false;
            } else {
                deliver(&mut gui, failed(ATTIC, "no answer"));
                gui.act(Act::SrvRetry);
                for other in other_failures() {
                    deliver(&mut gui, other);
                }
                assert!(gui.servers.switching.is_some(), "that is no answer of its");
            }
            deliver(&mut gui, asks());
            assert!(signs_in_at(&gui, ATTIC), "let in: {let_in}");
        }
    }

    /// More than one ask can be out at a server, picked twice or tried again,
    /// and each is refused. The next refusal brought the form just put away up
    /// again, or a new one in the place of the one being filled in, or whose
    /// password was on its way. Put away, it comes back by Try again or by a
    /// pick, and no other server's is put away with it.
    #[test]
    fn a_second_refusal_brings_no_form_and_takes_none() {
        let _en = english();
        let asks = || Event::NeedsLogin { server: ATTIC.into(), id: ATTIC.into(), token: None };
        let asked = || {
            let mut gui = two_server_gui();
            gui.app.connected = false;
            deliver(&mut gui, asks());
            gui
        };
        let send = |gui: &mut Gui, password: &str| {
            gui.servers.form.as_mut().unwrap().password = password.into();
            if password.is_empty() {
                gui.act(Act::FormToggle(4));
            }
            gui.act(Act::FormSubmit);
            assert!(gui.servers.form.as_ref().is_some_and(|f| f.submitting));
        };
        let mut gui = asked();
        send(&mut gui, "wrong");
        deliver(&mut gui, asks());
        assert!(gui.servers.form.as_ref().is_some_and(|f| f.submitting), "the password is still on its way");
        deliver(&mut gui, failed(ATTIC, "login failed"));
        assert_eq!(gui.servers.form.as_ref().and_then(|f| f.error.as_deref()), Some("login failed"));
        // An attempt without an account carries no token: a refusal of one is
        // the answer to an ask from before it.
        let mut gui = asked();
        send(&mut gui, "");
        deliver(&mut gui, Event::NeedsLogin { server: ATTIC.into(), id: ATTIC.into(), token: Some("old".into()) });
        assert!(gui.servers.form.as_ref().is_some_and(|f| f.submitting && f.public), "the attempt is still on its way");
        deliver(&mut gui, asks());
        assert!(gui.servers.form.as_ref().is_some_and(|f| !f.submitting && !f.public), "and this is what became of it");

        for sent in [None, Some("wrong"), Some("")] {
            let mut gui = asked();
            if let Some(password) = sent {
                send(&mut gui, password);
            }
            gui.act(Act::FormCancel);
            for _ in 0..2 {
                deliver(&mut gui, asks());
                assert!(gui.servers.form.is_none(), "{sent:?}");
            }
            gui.act(Act::SrvRetry);
            deliver(&mut gui, asks());
            assert!(signs_in_at(&gui, ATTIC), "{sent:?}");
        }

        // A pasted code's, sent twice, and put away.
        let mut gui = two_server_gui();
        gui.app.connected = false;
        let dial = crate::quickconnect::testing::sample_id();
        gui.servers.pending_dial = Some(dial.clone());
        deliver(&mut gui, Event::TunnelUp { id: dial.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
        let codes = || Event::NeedsLogin { server: BRIDGE.into(), id: dial.clone(), token: None };
        code_hears(&mut gui, codes());
        gui.servers.form.as_mut().unwrap().username = "ann".into();
        code_hears(&mut gui, codes());
        assert_eq!(gui.servers.form.as_ref().map(|f| f.username.as_str()), Some("ann"));
        send(&mut gui, "");
        gui.act(Act::FormCancel);
        deliver(&mut gui, asks());
        assert!(signs_in_at(&gui, ATTIC));
    }

    /// An older ask's failure lets the form be sent again: the same server's,
    /// so nothing tells it from the sign-in's own. What became of the password
    /// comes after that, and was said nowhere: the line went on asking for the
    /// sign-in.
    #[test]
    fn a_wrong_password_is_said_whatever_failed_before_it() {
        let _en = english();
        let mut gui = two_server_gui();
        gui.app.connected = false;
        deliver(&mut gui, Event::NeedsLogin { server: ATTIC.into(), id: ATTIC.into(), token: None });
        gui.servers.form.as_mut().unwrap().password = "wrong".into();
        gui.act(Act::FormSubmit);
        let said = |gui: &Gui| gui.note().map(|(text, _)| text);
        for (error, line) in [("no answer", "this server needs a sign-in"), ("login failed", "! login failed")] {
            deliver(&mut gui, failed(ATTIC, error));
            assert_eq!(gui.servers.form.as_ref().and_then(|f| f.error.as_deref()), Some("no answer"));
            assert_eq!(said(&gui).as_deref(), Some(line));
        }
        // A pasted code's form says it itself, for the line is the session's.
        let (mut gui, id) = dialling();
        deliver(&mut gui, Event::TunnelUp { id: id.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
        code_hears(&mut gui, Event::NeedsLogin { server: BRIDGE.into(), id: id.clone(), token: None });
        let form = gui.servers.form.as_mut().unwrap();
        (form.username, form.password) = ("ann".into(), "wrong".into());
        gui.act(Act::FormSubmit);
        for error in ["no answer", "login failed"] {
            code_hears(&mut gui, failed(&id, error));
            let form = gui.servers.form.as_ref().unwrap();
            assert_eq!((form.submitting, form.error.as_deref()), (false, Some(error)));
        }
    }

    /// An attempt without an account that was refused after such a failure was
    /// not answered: the form went on saying what had failed before it, with
    /// Public server still ticked. A refusal from before the attempt that is
    /// out now says nothing of that one.
    #[test]
    fn an_attempt_without_an_account_is_answered_whatever_failed_before_it() {
        let _en = english();
        let code = crate::quickconnect::testing::sample_id();
        let hears = |gui: &mut Gui, answer: Event| {
            if gui.servers.pending_dial.is_some() { code_hears(gui, answer) } else { deliver(gui, answer) }
        };
        let freed = |server: &str, id: &str| {
            let mut gui = two_server_gui();
            gui.app.connected = false;
            gui.servers.pending_dial = (id == code).then(|| code.clone());
            deliver(&mut gui, Event::TunnelUp { id: code.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
            hears(&mut gui, Event::NeedsLogin { server: server.into(), id: id.into(), token: None });
            gui.act(Act::FormToggle(4));
            gui.act(Act::FormSubmit);
            hears(&mut gui, failed(id, "no answer"));
            let form = gui.servers.form.as_mut().unwrap();
            assert_eq!((form.submitting, form.error.as_deref()), (false, Some("no answer")));
            form.username = "ann".into();
            gui
        };
        for (server, id) in [(ATTIC, ATTIC.to_string()), (BRIDGE, code.clone())] {
            let asks = || Event::NeedsLogin { server: server.into(), id: id.clone(), token: None };
            let mut gui = freed(server, &id);
            for _ in 0..2 {
                hears(&mut gui, asks());
                let form = gui.servers.form.as_ref().unwrap();
                assert_eq!(form.error.as_deref(), Some("this server asks for a sign-in \u{2014} uncheck Public server"), "{server}");
                assert_eq!((form.username.as_str(), form.public, form.submitting), ("ann", true, false));
            }
            // Unticked by then, nobody has to be told. And with a password on
            // its way, it is of the attempt before.
            let mut gui = freed(server, &id);
            gui.act(Act::FormToggle(4));
            let said = gui.servers.form.as_ref().and_then(|f| f.error.clone());
            for submitting in [false, true] {
                if submitting {
                    gui.servers.form.as_mut().unwrap().password = "secret".into();
                    gui.act(Act::FormSubmit);
                }
                hears(&mut gui, asks());
                let form = gui.servers.form.as_ref().unwrap();
                assert_eq!((form.username.as_str(), form.public, form.submitting), ("ann", false, submitting), "{server}");
                assert_eq!(form.error, said.clone().filter(|_| !submitting), "{server}");
            }
        }
    }

    #[test]
    fn a_needs_login_during_a_switch_opens_the_sign_in_form() {
        let mut gui = two_server_gui();
        gui.app.connected = false;
        gui.servers.switching = Some("http://attic.local:3000".into());
        deliver(&mut gui, attics());
        let form = gui.servers.form.as_ref().expect("the form opened");
        assert!(form.signs_in(), "this sign-in rides the funnel, not a one-shot client");
        assert_eq!(form.username, "paul", "the saved entry prefills");
        assert_eq!(form.focus, 1, "straight to the username");
    }

    /// One event as the loop delivers it: the shell looks first, then the
    /// App, whose asks go out, unless the shell keeps it; and a sign-in that
    /// is owed opens where it can.
    fn deliver(gui: &mut Gui, event: Event) {
        if observe(gui, &event) {
            let effects = app_hears(gui, event.undialled());
            gui.pend(effects);
        }
        settle(gui);
    }

    /// The same of an answer to what the code pasted last has asked.
    fn code_hears(gui: &mut Gui, answer: Event) {
        let dial = gui.servers.dials;
        deliver(gui, Event::Dialled { dial, answer: Box::new(answer) });
    }

    /// What a pasted code has asked, of all that waits to go out.
    fn code_asks(gui: &Gui) -> Vec<ApiCmd> {
        let asks = |effect: &Effect| if let Effect::Api(ApiCmd::Dial { ask, .. }) = effect { Some((**ask).clone()) } else { None };
        gui.pending.iter().filter_map(asks).collect()
    }

    /// The Connect or the sign-in for `id` came to nothing.
    fn failed(id: &str, why: &str) -> Event {
        Event::ConnectFailed { id: id.into(), why: why.into() }
    }

    /// What failed for others, in the two ways it is told: an error that names
    /// no ask, and a room's ask with why. The folder is the first that a test's
    /// window asks for, of the server it is at, or was until it was left.
    fn other_failures() -> [Event; 3] {
        let folder = ApiCmd::Browse { path: crate::api::BEST_START.into(), generation: 0 };
        let path = ApiCmd::Journey { start: "a.mp3".into(), end: "b.mp3".into(), length: 10 };
        let did_not_come = |ask: ApiCmd| Event::Failed { ask: Box::new(ask), why: "no such folder".into() };
        [Event::Error("couldn't rename Road: gone".into()), did_not_come(folder), did_not_come(path)]
    }

    /// What can land while a server is waited for and is no answer of its: a
    /// room's failure, and all that another says, which was left before it
    /// had answered or has a song in the queue.
    fn of_others() -> Vec<Event> {
        let barn = || "http://barn.local:3000".to_string();
        let (_, far) = crate::quickconnect::testing::code_for(9);
        let mut all = Vec::from(other_failures());
        all.extend([
            failed(&barn(), "no answer"),
            Event::NeedsLogin { server: barn(), id: barn(), token: None },
            Event::TunnelFailed { id: far, rejected: true, why: "wrong or rotated".into() },
            Event::Connected { server: barn(), id: barn(), username: None, token: None, ping: Box::default() },
        ]);
        all
    }

    /// Whatever failed while a switch was out ended it, and so did the server
    /// left before it, answering late: the room said that the one picked was
    /// offline while it was on its way, and where that asked for a sign-in
    /// next, no form opened. The bar goes on saying where the switch leads:
    /// only what names no ask is said over it.
    #[test]
    fn a_switch_waits_for_the_server_picked_and_for_no_other() {
        let _en = english();
        let _scratch = Scratch::new("gui-switch-answers");
        let office = "http://office.local:3000";
        let switching = || {
            let mut gui = two_server_gui();
            config::save(&gui.config).unwrap();
            switch_to(&mut gui, 1);
            assert_eq!(disconnected_view(&gui), Disconnected::Reaching);
            gui
        };
        for event in of_others() {
            let (what, names_no_ask) = (format!("{event:?}"), matches!(event, Event::Error(_)));
            let mut gui = switching();
            gui.hear();
            let says = gui.note();
            deliver(&mut gui, event);
            gui.hear();
            assert_eq!((gui.servers.switching.as_deref(), gui.app.session.server_id.as_str()), (Some(office), office), "{what}");
            assert_eq!(disconnected_view(&gui), Disconnected::Reaching, "{what}");
            assert!(gui.servers.form.is_none() && says.is_some(), "{what}");
            assert_eq!(gui.note() != says, names_no_ask, "{what}: {:?}", gui.note());
        }
        let mut gui = switching();
        deliver(&mut gui, failed(office, "no answer"));
        assert!(gui.servers.switching.is_none() && gui.note.is_none());
        assert_ne!(disconnected_view(&gui), Disconnected::Reaching);
    }

    /// Whatever failed while a pasted code was dialled was said under it, as
    /// if it were why its server does not open, and the form could be sent
    /// again. Its own failure the form says, and no line of the session's,
    /// which did not ask. What the same server says to the session, which is on
    /// its way there itself, was taken for the code's too: its failure stood
    /// under the code, its sign-in opened over it, and where it went well the
    /// code was saved without having been tried.
    #[test]
    fn a_dial_waits_for_its_own_server_and_tells_its_own_form() {
        let _en = english();
        let _scratch = Scratch::new("gui-dial-answers");
        let same = crate::quickconnect::testing::sample_id();
        let of_the_same = [
            failed(&same, "no answer"),
            Event::NeedsLogin { server: BRIDGE.into(), id: same.clone(), token: Some("old".into()) },
            Event::Connected { server: BRIDGE.into(), id: same.clone(), username: None, token: Some("old".into()), ping: Box::default() },
        ];
        for on_its_way in [false, true] {
            for event in of_others().into_iter().chain(of_the_same.iter().map(again)) {
                let what = format!("on its way: {on_its_way}, {event:?}");
                let (mut gui, id) = dialling();
                config::save(&gui.config).unwrap();
                if on_its_way {
                    (gui.app.session.server_id, gui.app.session.token) = (id.clone(), Some("old".into()));
                    (gui.app.connected, gui.app.connecting) = (false, true);
                }
                deliver(&mut gui, event);
                assert!(gui.servers.sending() && gui.servers.pending_dial.as_ref() == Some(&id), "{what}");
                assert!(gui.servers.form.as_ref().is_some_and(|form| form.error.is_none() && !form.signs_in()), "{what}");
                assert!(gui.app.session.tunnel_code.is_none(), "{what}");
            }
        }
        for on_its_way in [false, true] {
            let (mut gui, id) = dialling();
            gui.app.session.server_id = id.clone();
            (gui.app.connected, gui.app.connecting, gui.app.message) = (false, on_its_way, None);
            code_hears(&mut gui, failed(&id, "no answer"));
            let form = gui.servers.form.as_ref().unwrap();
            assert_eq!((form.submitting, form.error.as_deref()), (false, Some("no answer")));
            assert!(gui.servers.pending_dial.is_some(), "it can be sent again");
            assert_eq!((gui.app.connecting, gui.app.message.is_some()), (on_its_way, false));
        }
        // Its sign-in, once that is out, signs in with the account that the
        // session at the same server asks with. That is no answer to it either.
        for event in of_the_same.iter().map(again) {
            let what = format!("signing in: {event:?}");
            let (mut gui, id) = dialling();
            config::save(&gui.config).unwrap();
            deliver(&mut gui, Event::TunnelUp { id: id.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
            code_hears(&mut gui, Event::NeedsLogin { server: BRIDGE.into(), id: id.clone(), token: None });
            let form = gui.servers.form.as_mut().expect("its sign-in");
            (form.username, form.password) = ("ann".into(), "pw".into());
            gui.act(Act::FormSubmit);
            (gui.app.session.server_id, gui.app.session.token) = (id.clone(), Some("old".into()));
            (gui.app.connected, gui.app.connecting) = (false, true);
            deliver(&mut gui, event);
            assert!(gui.servers.sending() && gui.servers.pending_dial.as_ref() == Some(&id), "{what}");
            assert!(gui.servers.form.as_ref().is_some_and(|form| form.error.is_none() && form.signs_in()), "{what}");
        }
    }

    /// The session can be on its way to the very server whose code is pasted.
    /// What the code's own ask is told is no news of that: the window and the
    /// App wait for it still, whatever the code's form was told, and told again.
    #[test]
    fn what_a_dial_is_told_ends_no_wait_of_the_sessions() {
        let _en = english();
        let asks = |id: &str| Event::NeedsLogin { server: BRIDGE.into(), id: id.into(), token: None };
        for answer in [asks, |id: &str| failed(id, "no answer")] {
            let (mut gui, id) = dialling();
            deliver(&mut gui, Event::TunnelUp { id: id.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
            gui.app.session.server_id = id.clone();
            (gui.app.connected, gui.app.connecting) = (false, true);
            gui.servers.switching = Some(id.clone());
            for time in ["once", "twice"] {
                let what = format!("{time}: {:?}", answer(&id));
                code_hears(&mut gui, answer(&id));
                assert!(gui.app.connecting, "{what}");
                assert_eq!(gui.servers.switching.as_ref(), Some(&id), "{what}");
            }
        }
    }

    /// A sign-in goes through its server's tunnel, a connected server's
    /// through its parent's. Where that goes while the sign-in is out, nothing
    /// else tells the form so: it would say that it is connecting for good.
    #[test]
    fn a_tunnel_that_goes_under_a_sign_in_sets_its_form_free() {
        let _en = english();
        let (_, barn) = crate::quickconnect::testing::code_for(1);
        for peer in [None, Some(7)] {
            let id = peer.map_or(barn.clone(), |row| config::peer_identity(&barn, row));
            let mut gui = two_server_gui();
            gui.config.servers.push(entry(&barn, Some("paul")));
            gui.app.connected = false;
            gui.app.session.server_id = id.clone();
            gui.app.session.peer = peer.map(|row| (barn.clone(), row));
            deliver(&mut gui, Event::TunnelUp { id: barn.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
            deliver(&mut gui, Event::NeedsLogin { server: BRIDGE.into(), id, token: None });
            gui.servers.form.as_mut().expect("its sign-in").password = "pw".into();
            gui.act(Act::FormSubmit);
            assert!(gui.servers.sending(), "{peer:?}");
            deliver(&mut gui, Event::TunnelFailed { id: barn.clone(), rejected: false, why: "no route".into() });
            let form = gui.servers.form.as_ref().expect("to be sent again");
            assert_eq!((form.submitting, form.error.as_deref()), (false, Some("no route")), "{peer:?}");
        }
    }

    /// The form to sign in with has the name and the trust that are saved of
    /// its server. Of one that is not saved the session has them, and of any
    /// other nobody does.
    #[test]
    fn a_sign_in_form_opens_with_its_own_servers_name_and_trust() {
        let barn = "http://barn.local:3000";
        let mut gui = two_server_gui();
        gui.config.servers[0].self_signed = true;
        gui.app.session.server_id = barn.into();
        (gui.app.session.username, gui.app.session.self_signed) = (Some("ann".into()), true);
        for (account, username, trusted) in [(ATTIC, "paul", true), ("http://office.local:3000", "", false), (barn, "ann", true), ("http://loft.local", "", false)] {
            let form = sign_in_form(&gui, account.into());
            assert_eq!((form.username.as_str(), form.self_signed), (username, trusted), "{account}");
        }
    }

    /// Another of `event`, which is no `Clone`.
    fn again(event: &Event) -> Event {
        match event {
            Event::ConnectFailed { id, why } => failed(id, why),
            Event::NeedsLogin { server, id, token } => Event::NeedsLogin { server: server.clone(), id: id.clone(), token: token.clone() },
            Event::Connected { server, id, token, .. } => {
                Event::Connected { server: server.clone(), id: id.clone(), username: None, token: token.clone(), ping: Box::default() }
            }
            other => panic!("{other:?}"),
        }
    }

    /// The same of a sign-in that is out, and what a server left before says
    /// late took the place of the one being signed in to, whose form went.
    /// For a connected server it is made at the parent: neither that server's
    /// own tunnel nor another of the parent's has a say in it.
    #[test]
    fn a_sign_in_waits_for_its_own_server_and_no_other_takes_its_place() {
        let _en = english();
        let _scratch = Scratch::new("gui-sign-in-answers");
        for id in [ATTIC.to_string(), config::peer_identity(ATTIC, 3)] {
            let shed = config::peer_identity(ATTIC, 5);
            let of_attics = [
                Event::TunnelFailed { id: config::peer_identity(ATTIC, 3), rejected: true, why: "expired".into() },
                Event::Connected { server: ATTIC.into(), id: shed, username: None, token: None, ping: Box::default() },
            ];
            for event in of_others().into_iter().chain(of_attics) {
                let what = format!("{id}: {event:?}");
                let mut gui = two_server_gui();
                config::save(&gui.config).unwrap();
                gui.app.connected = false;
                gui.app.session.server_id = id.clone();
                gui.app.session.peer = config::peer_identity_parts(&id).map(|(row, parent)| (parent.to_string(), row));
                deliver(&mut gui, Event::NeedsLogin { server: ATTIC.into(), id: id.clone(), token: None });
                gui.servers.form.as_mut().expect("its sign-in").password = "pw".into();
                gui.act(Act::FormSubmit);
                deliver(&mut gui, event);
                assert!(gui.servers.sending() && !gui.app.connected, "{what}");
                assert_eq!(gui.app.session.server_id, id, "{what}");
                deliver(&mut gui, failed(&id, "login failed"));
                let form = gui.servers.form.as_ref().expect("to be sent again");
                assert_eq!((form.submitting, form.error.as_deref()), (false, Some("login failed")), "{what}");
            }
        }
    }

    /// A sign-in's form kept the port that had asked. The tunnel came back at
    /// another while the password was typed, and the port was another
    /// server's: that one was sent the password, with the token that opens its
    /// own tunnel. While the tunnel was down it went to a port that anything
    /// on the computer may have taken. And the form named the port, or the
    /// connected server that has no accounts, and not whose password it wants.
    #[test]
    fn a_sign_in_goes_where_its_server_stands_as_it_is_sent() {
        let _en = english();
        let [(_, barn), (_, shed)] = [1, 2].map(crate::quickconnect::testing::code_for);
        let name = crate::quickconnect::display_server(&barn);
        for (what, peer, of_a_dial) in [("its own", None, false), ("a peer's", Some(7), false), ("a pasted code's", None, true)] {
            let mut gui = two_server_gui();
            gui.config.servers.push(entry(&barn, Some("paul")));
            let id = peer.map_or(barn.clone(), |row| config::peer_identity(&barn, row));
            if of_a_dial {
                gui.servers.pending_dial = Some(barn.clone());
            } else {
                gui.app.connected = false;
                gui.app.session.server_id = id.clone();
                gui.app.session.peer = peer.map(|row| (barn.clone(), row));
            }
            let up = |of: &str, port: u16, token: &str| Event::TunnelUp {
                id: of.into(),
                local_url: format!("http://127.0.0.1:{port}"),
                local_token: token.into(),
            };
            deliver(&mut gui, up(&barn, 5000, "barn's"));
            let asks = Event::NeedsLogin { server: BRIDGE.into(), id, token: None };
            if of_a_dial { code_hears(&mut gui, asks) } else { deliver(&mut gui, asks) }
            let form = gui.servers.form.as_mut().expect("its sign-in");
            assert_eq!(form.username, "paul", "{what}");
            form.password = "pw".into();
            let rows = draw(&mut gui);
            let label = t!("gui.srv.form_server").to_string();
            let at = rows.iter().position(|row| row.contains(&label)).unwrap_or_else(|| panic!("{}", rows.join("\n")));
            assert!(rows[at + 1].contains(&name), "{what}: {}", rows[at + 1]);

            gui.app.tunnels.remove(&barn);
            gui.pending.clear();
            gui.act(Act::FormSubmit);
            assert!(gui.pending.is_empty(), "{what}: {:?}", gui.pending);
            let form = gui.servers.form.as_mut().unwrap();
            assert_eq!(form.error.clone(), Some(t!("gui.srv.offline", server = &name).to_string()), "{what}");
            assert!(form.password.is_empty() && !form.submitting, "{what}");
            assert!(!gui.app.signing_in, "{what}");

            deliver(&mut gui, up(&shed, 5000, "shed's"));
            deliver(&mut gui, up(&barn, 5001, "barn's next"));
            gui.servers.form.as_mut().unwrap().password = "pw".into();
            gui.pending.clear();
            gui.act(Act::FormSubmit);
            let asks = gui.pending.iter().filter_map(|effect| match effect {
                Effect::Api(ApiCmd::Dial { ask, .. }) => Some(&**ask),
                Effect::Api(ask) => Some(ask),
                _ => None,
            });
            let logins: Vec<_> = asks
                .filter_map(|ask| match ask {
                    ApiCmd::Login { server, identity, local_token, peer, .. } => {
                        Some((server.as_str(), identity.as_str(), local_token.as_deref(), *peer))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(logins, [("http://127.0.0.1:5001", barn.as_str(), Some("barn's next"), peer)], "{what}");
        }
    }

    const ATTIC: &str = "http://attic.local:3000";
    const BRIDGE: &str = "http://127.0.0.1:5000";

    /// The Connect over Nas' own tunnel, answered with a 401.
    fn turned_away() -> Event {
        Event::NeedsLogin { server: BRIDGE.into(), id: config::peer_identity(ATTIC, 3), token: Some("guest-T1".into()) }
    }

    /// attic asks for a sign-in, on the way to Nas.
    fn attic_asks() -> Event {
        Event::NeedsLogin { server: ATTIC.into(), id: config::peer_identity(ATTIC, 3), token: Some("at".into()) }
    }

    /// Switching to Nas, a connected server of attic's whose own tunnel is
    /// up: the Connect over it is out. With its identity.
    fn reaching_a_peer_directly() -> (Gui, String) {
        use crate::tui::app::{DirectState, KnownServer, Session};
        let pid = config::peer_identity(ATTIC, 3);
        let mut gui = two_server_gui();
        let known = |id: &str, name: &str, peer| KnownServer {
            id: id.into(),
            name: name.into(),
            token: Some("at".into()),
            username: None,
            self_signed: false,
            peer,
            pairing: None, dj: Default::default(),
        };
        gui.app.servers = vec![known(ATTIC, "attic", None), known(&pid, "Nas", Some((ATTIC.into(), 3)))];
        gui.app.direct_offered.insert(ATTIC.into());
        let ticket = crate::api::types::DirectTicket {
            ticket: "mstrfedg1:T1".into(),
            guest_token: "guest-T1".into(),
            endpoint_id: None,
            issued_at: None,
            expires_at: None,
        };
        gui.app.direct.insert(pid.clone(), DirectState { ticket: Some(ticket), ..Default::default() });
        deliver(&mut gui, Event::TunnelUp { id: pid.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
        let session = Session {
            server: ATTIC.into(),
            server_id: pid.clone(),
            token: Some("at".into()),
            peer: Some((ATTIC.into(), 3)),
            ..Default::default()
        };
        let effects = gui.app.adopt_server(session, None);
        gui.pend(effects);
        gui.servers.switching = Some(pid.clone());
        gui.note = Some(("reaching Nas…".into(), false));
        assert_eq!(connects(&gui), [BRIDGE], "over its own tunnel");
        gui.pending.clear();
        (gui, pid)
    }

    /// The addresses the Connects waiting to go out are for.
    fn connects(gui: &Gui) -> Vec<&str> {
        gui.pending
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::Connect { server, .. }) => Some(server.as_str()),
                _ => None,
            })
            .collect()
    }

    /// The form this shell opens for a switch whose server asked for a
    /// sign-in was opened for a peer's own tunnel too, at its loopback
    /// address: a password typed there goes to another operator's server.
    /// The App goes on through the parent, and the note says so meanwhile.
    #[test]
    fn a_peers_own_tunnel_asking_for_a_sign_in_opens_no_form() {
        let _en = english();
        let (mut gui, pid) = reaching_a_peer_directly();
        deliver(&mut gui, turned_away());
        assert!(gui.servers.form.is_none(), "no form at the peer's tunnel");
        assert_eq!(connects(&gui), [ATTIC], "the session goes on through its parent");
        assert_eq!(gui.servers.switching.as_deref(), Some(pid.as_str()), "the switch is still out");
        assert_eq!(gui.note.as_ref().map(|(text, _)| text.as_str()), Some("Renewing access to Nas…"));
        // The parent asking is the parent's own sign-in.
        deliver(&mut gui, attic_asks());
        assert_eq!(gui.servers.form.as_ref().map(|f| f.server.as_str()), Some(ATTIC));

        // The tunnel let go before the answer landed: the address is no less
        // the peer's.
        let (mut gui, _) = reaching_a_peer_directly();
        let declined = || {
            let answer = crate::api::types::DirectAnswer::Denied("federation is off there".into());
            Event::DirectAccess { parent: ATTIC.into(), id: 3, answer }
        };
        deliver(&mut gui, declined());
        deliver(&mut gui, turned_away());
        assert!(gui.servers.form.is_none(), "nor at one just let go");

        // A session on it, let go: a second read's 401.
        let (mut gui, pid) = reaching_a_peer_directly();
        let ping = Box::default();
        let token = Some("guest-T1".into());
        deliver(&mut gui, Event::Connected { server: BRIDGE.into(), id: pid, username: None, token, ping });
        deliver(&mut gui, declined());
        deliver(&mut gui, Event::Unauthorized { token: Some("guest-T1".into()) });
        assert!(gui.servers.form.is_none() && gui.app.connected, "nor for a session on its way off it");

        // And one moved to the parent's proxies, whose folder was asked over
        // the tunnel while it was on its way.
        let folder = gui.app.path.clone();
        gui.pend(vec![gui.app.ask_folder(folder)]);
        let identity = gui.app.session.server_id.clone();
        deliver(&mut gui, Event::Retargeted { identity, server: ATTIC.into(), token: Some("at".into()) });
        deliver(&mut gui, Event::Unauthorized { token: Some("guest-T1".into()) });
        assert!(gui.servers.form.is_none() && gui.app.connected, "nor at the parent, for a guest's 401");

        // The switch went elsewhere meanwhile: its own note stands.
        let (mut gui, _) = reaching_a_peer_directly();
        gui.servers.switching = Some("http://office.local:3000".into());
        gui.note = Some(("reaching office…".into(), false));
        let office = crate::tui::app::Session { server: "http://office.local:3000".into(), ..Default::default() };
        gui.app.adopt_server(office, None);
        deliver(&mut gui, turned_away());
        assert!(gui.servers.form.is_none(), "nor for a peer the session left");
        assert_eq!(gui.note.as_ref().map(|(text, _)| text.as_str()), Some("reaching office…"));
        // Nor at the parent, asking on the way to that peer: what is typed
        // now is office's.
        deliver(&mut gui, attic_asks());
        assert!(gui.servers.form.is_none(), "nor for the parent of one");
    }

    /// The form sent as public, for a parent that wants an account after all:
    /// its refusal names no token, where the session has one. The form comes
    /// back, or it would say "connecting" for good.
    #[test]
    fn a_public_sign_in_refused_opens_the_form_again() {
        let _en = english();
        let (mut gui, _) = reaching_a_peer_directly();
        deliver(&mut gui, turned_away());
        deliver(&mut gui, attic_asks());
        gui.servers.form.as_mut().expect("attic's sign-in").public = true;
        submit_form(&mut gui);
        assert!(gui.servers.form.as_ref().is_some_and(|f| f.submitting));
        let id = config::peer_identity(ATTIC, 3);
        deliver(&mut gui, Event::NeedsLogin { server: ATTIC.into(), id, token: None });
        assert!(gui.servers.form.as_ref().is_some_and(|f| f.server == ATTIC && !f.submitting));
    }

    /// The parent's own answer, late, while its peer is on its way: it put
    /// out the switch's note and marker, and the parent, asking for a sign-in
    /// for the peer next, had no form opened: the player sat there with
    /// nothing to press.
    #[test]
    fn a_parents_late_answer_does_not_end_the_switch_to_its_peer() {
        let _en = english();
        let ping = Box::default;
        let (mut gui, pid) = reaching_a_peer_directly();
        deliver(&mut gui, Event::Connected { server: ATTIC.into(), id: ATTIC.into(), username: None, token: None, ping: ping() });
        assert_eq!(gui.servers.switching.as_deref(), Some(pid.as_str()));
        deliver(&mut gui, turned_away());
        assert_eq!(connects(&gui), [ATTIC]);
        deliver(&mut gui, attic_asks());
        assert_eq!(gui.servers.form.as_ref().map(|f| f.server.as_str()), Some(ATTIC));
        // Nor does it end the sign-in that is made for the peer. That comes
        // back as the peer, and the switch is over.
        let form = gui.servers.form.as_mut().unwrap();
        (form.username, form.password) = ("paul".into(), "pw".into());
        gui.act(Act::FormSubmit);
        deliver(&mut gui, Event::Connected { server: ATTIC.into(), id: ATTIC.into(), username: None, token: None, ping: ping() });
        assert!(gui.servers.sending() && !gui.app.connected);
        let token = Some("new".into());
        deliver(&mut gui, Event::Connected { server: ATTIC.into(), id: pid, username: Some("paul".into()), token, ping: ping() });
        assert!(gui.app.connected && gui.servers.switching.is_none() && gui.servers.form.is_none());
    }

    /// A Quick Connect server that opened by its answer alone, for it had been
    /// left before that came, or its code taken back, was saved with the last
    /// one's code. Its own was gone with that, which an admin alone can hand
    /// out again; and at the next launch it opened the other server, which was
    /// sent its sign-in. The shell lets neither through now ([`observe`]); the
    /// App is told of them here all the same.
    #[test]
    fn a_server_that_opens_by_its_answer_alone_keeps_its_own_pairing_code() {
        let _en = english();
        let scratch = Scratch::new("gui-late-code");
        let _ = &scratch;
        let [(barn_code, barn), (shed_code, shed), (_, far)] = [1, 2, 3].map(crate::quickconnect::testing::code_for);
        let config = Config { servers: vec![entry(&barn, None), entry(&shed, None)], ..Default::default() };
        config::save(&config).unwrap();
        let mut credentials = config::Credentials::default();
        config::store_pairing(&mut credentials, &barn, Some(barn_code.clone()));
        config::store_pairing(&mut credentials, &shed, Some(shed_code.clone()));
        config::save_credentials(&credentials).unwrap();
        let mut gui = Gui::new(config, true, App::new(None, None, None));
        super::super::refresh_book(&mut gui);
        for (id, local_url) in [(&barn, BRIDGE), (&shed, "http://127.0.0.1:5001")] {
            deliver(&mut gui, Event::TunnelUp { id: id.clone(), local_url: local_url.into(), local_token: "lt".into() });
        }
        let saved = |gui: &mut Gui| {
            for effect in std::mem::take(&mut gui.pending) {
                if effect == Effect::SaveSession {
                    crate::tui::save_login(&gui.app).unwrap();
                }
            }
            let credentials = config::load_credentials().unwrap();
            let codes = credentials.pairings.iter().map(|entry| (entry.server.clone(), entry.code.clone()));
            codes.collect::<std::collections::BTreeSet<_>>()
        };
        let own: std::collections::BTreeSet<_> = [(barn.clone(), barn_code.clone()), (shed.clone(), shed_code)].into();
        let answered = |gui: &mut Gui, id: &str, signed_in: bool| {
            let given = |what: &str| signed_in.then(|| what.to_string());
            let (server, id, username, token) = (BRIDGE.to_string(), id.to_string(), given("paul"), given("jwt"));
            let effects = gui.app.apply_event(Event::Connected { server, id, username, token, ping: Box::default() });
            gui.pend(effects);
        };
        // Barn, shed and barn again are picked before the first has answered.
        for pick in [&barn, &shed, &barn] {
            let row = gui.config.servers.iter().position(|s| s.url == **pick).unwrap();
            switch_to(&mut gui, row);
        }
        for (id, signed_in) in [(&barn, false), (&shed, false), (&barn, false), (&shed, true)] {
            answered(&mut gui, id, signed_in);
            assert_eq!(gui.app.session.server_id, *id);
            assert_eq!(saved(&mut gui), own, "{id}, signed in: {signed_in}");
        }
        // A peer's code is its parent's.
        gui.app.session.tunnel_code = Some(barn_code.clone());
        answered(&mut gui, &config::peer_identity(&barn, 7), false);
        assert_eq!(gui.app.session.tunnel_code.as_ref(), Some(&barn_code));
        // The code taken back was a new server's: that has no way to it.
        answered(&mut gui, &far, true);
        assert_eq!((gui.app.session.server_id.clone(), saved(&mut gui)), (far.clone(), own));
        assert!(config::load().unwrap().servers.iter().all(|s| s.url != far), "not listed");
    }

    /// A Quick Connect server's code pasted while one of its connected
    /// servers is browsed, and the dial asked to sign in: the sign-in keeps
    /// the peer, and comes back as the peer. The code is seated by it all the
    /// same, or the dial would hang over every session after it.
    #[test]
    fn a_dials_sign_in_that_comes_back_as_a_peer_still_seats_the_code() {
        let _en = english();
        for another_failed in [false, true] {
            sign_in_at_a_dial_as_a_peer(another_failed);
        }
    }

    /// Another request's failure says nothing of what the form has sent.
    fn sign_in_at_a_dial_as_a_peer(another_failed: bool) {
        let (mut gui, _) = reaching_a_peer_directly();
        let dial = crate::quickconnect::testing::sample_id();
        let pid = config::peer_identity(&dial, 3);
        gui.app.session.server_id = pid.clone();
        gui.app.session.peer = Some((dial.clone(), 3));
        gui.app.connecting = false;
        gui.servers.switching = None;
        gui.servers.pending_dial = Some(dial.clone());
        gui.servers.pending_code = Some("mstr1:new".into());
        gui.app.tunnel_hold = Some(dial.clone());
        deliver(&mut gui, Event::TunnelUp { id: dial.clone(), local_url: "http://127.0.0.1:6000".into(), local_token: "lt".into() });
        code_hears(&mut gui, Event::NeedsLogin { server: "http://127.0.0.1:6000".into(), id: dial, token: None });
        {
            let form = gui.servers.form.as_mut().expect("the dial's sign-in");
            (form.username, form.password) = ("paul".into(), "pw".into());
        }
        gui.pending.clear();
        submit_form(&mut gui);
        assert!(matches!(code_asks(&gui)[..], [ApiCmd::Login { peer: Some(3), .. }]), "{:?}", gui.pending);
        if another_failed {
            for other in other_failures() {
                deliver(&mut gui, other);
            }
        }
        let (username, token) = (Some("paul".into()), Some("new".into()));
        gui.app.path = "music/Air".into();
        code_hears(&mut gui, Event::Connected { server: "http://127.0.0.1:6000".into(), id: pid, username, token, ping: Box::default() });
        assert!(gui.servers.pending_dial.is_none() && gui.app.tunnel_hold.is_none());
        assert_eq!(gui.app.session.tunnel_code.as_deref(), Some("mstr1:new"));
        let stays = |effect: &Effect| matches!(effect, Effect::Api(ApiCmd::Browse { path, .. }) if path == "music/Air");
        assert!(gui.pending.iter().any(stays), "where it was: {:?}", gui.pending);
    }

    /// attic, its connected server Nas, and office, saved; the session is on
    /// its way to Nas through attic, and nothing else waits to go out. With
    /// Nas' identity.
    fn reaching_nas() -> (Gui, String) {
        let pid = config::peer_identity(ATTIC, 3);
        let mut gui = two_server_gui();
        let peer = config::PeerEntry { parent: ATTIC.into(), id: 3, name: "Nas".into(), missing: false, hidden: false };
        gui.config.servers.push(ServerEntry { url: pid.clone(), peer: Some(peer), ..Default::default() });
        gui.config_ok = true;
        config::save(&gui.config).unwrap();
        super::super::refresh_book(&mut gui);
        let at = saved_at(&gui, &pid);
        switch_to(&mut gui, at);
        assert_eq!(gui.app.session.server_id, pid);
        gui.pending.clear();
        (gui, pid)
    }

    fn saved_at(gui: &Gui, url: &str) -> usize {
        gui.config.servers.iter().position(|e| e.url == url).expect("it is saved")
    }

    /// `id` answers the Connect that is out for it, through attic.
    fn answers(gui: &mut Gui, id: &str) {
        deliver(gui, Event::Connected { server: ATTIC.into(), id: id.into(), username: None, token: None, ping: Box::default() });
        assert!(gui.app.connected);
        gui.pending.clear();
    }

    /// attic's list of its connected servers comes, and is folded in.
    fn attic_lists(gui: &mut Gui, peers: &[(i64, &str)]) {
        let peers = peers.iter().map(|(id, name)| crate::api::types::PeerListing { id: *id, name: name.to_string() });
        deliver(gui, Event::FederationPeers { parent: ATTIC.into(), peers: Some(peers.collect()) });
        next_frame(gui);
    }

    /// The line at the bottom, as the next frame has it.
    fn line(gui: &mut Gui) -> Option<String> {
        gui.hear();
        gui.note().map(|(words, _)| words)
    }

    /// The settings cannot be read any more. The words for what is not saved
    /// then.
    fn unreadable() -> String {
        std::fs::write(config::config_path().unwrap(), "servers = what\n").unwrap();
        could_not_save(&config::load().map(|_| ()).expect_err("it does not load"))
    }

    fn next_frame(gui: &mut Gui) {
        super::super::tests::loop_frame(gui, 100, 30);
    }

    fn said(gui: &Gui) -> Option<&str> {
        gui.note.as_ref().map(|(text, _)| text.as_str())
    }

    /// The saved servers of one's own, on the disk.
    fn own_ones() -> usize {
        config::load().unwrap().servers.iter().filter(|e| e.peer.is_none()).count()
    }

    /// Nothing did what clause 23 says: the session stayed on a server its
    /// parent shares no longer, every press an error, and the servers room
    /// alone said why. Its own Connect had failed by then, as often as not.
    #[test]
    fn a_server_its_parent_lists_no_longer_hands_the_session_to_the_parent() {
        let _en = english();
        let _scratch = Scratch::new("gui-delisted");
        for up in [true, false] {
            let (mut gui, pid) = reaching_nas();
            if up {
                answers(&mut gui, &pid);
            } else {
                deliver(&mut gui, failed(&pid, "no answer"));
            }
            attic_lists(&mut gui, &[(4, "Loft")]);
            let words = said(&gui).expect("it is said").to_string();
            assert!(words.starts_with("Nas: no longer shared by ") && !words.contains('!'), "{words}");
            assert_eq!(gui.app.session.server_id, pid, "and the frame that says it moves nothing");
            next_frame(&mut gui);
            assert_eq!((gui.app.session.server_id.as_str(), &gui.app.session.peer), (ATTIC, &None), "up: {up}");
            assert_ne!(said(&gui), Some(words.as_str()), "attic is on its way");
            answers(&mut gui, ATTIC);
            assert_eq!(said(&gui), Some(words.as_str()), "why it is attic that is up");
            assert_eq!(own_ones(), 2);
        }

        // Nas' own Connect fails behind the move, and is not attic's.
        let (mut gui, pid) = reaching_nas();
        attic_lists(&mut gui, &[]);
        let words = said(&gui).expect("it is said").to_string();
        next_frame(&mut gui);
        assert_eq!(gui.app.session.server_id, ATTIC);
        deliver(&mut gui, failed(&pid, "no answer"));
        answers(&mut gui, ATTIC);
        assert_eq!(said(&gui), Some(words.as_str()));

        // Its parent is not saved any more: there is nowhere to go.
        let (mut gui, pid) = reaching_nas();
        answers(&mut gui, &pid);
        gui.config.servers.retain(|e| e.url != ATTIC);
        config::save(&gui.config).unwrap();
        attic_lists(&mut gui, &[]);
        next_frame(&mut gui);
        assert_eq!(gui.app.session.server_id, pid);
        assert!(said(&gui).is_some_and(|words| words.starts_with("Nas: ")), "{:?}", gui.note);
    }

    /// The list comes by itself: a session taken from under an open sheet,
    /// half a filter or a word half typed on Now Playing would be a move nobody
    /// made. It waits, and is let go where the user goes elsewhere first, or the
    /// server is listed again.
    #[test]
    fn a_session_waits_for_the_users_hands_before_it_leaves_for_the_parent() {
        let _en = english();
        let _scratch = Scratch::new("gui-delisted-waits");
        let sheet = |gui: &mut Gui, up: bool| {
            if up {
                let origin = crate::tui::app::Origin { server: ATTIC.into(), peer: Some(3) };
                let track = crate::api::types::Track { filepath: "music/a.mp3".into(), metadata: Default::default() };
                super::super::actions::open_for(gui, origin, track, None, None);
            } else {
                gui.actions.sheet = None;
            }
        };
        fn on_now_playing(gui: &mut Gui, up: bool) {
            gui.act(Act::Screen(if up { Screen::NowPlaying } else { Screen::Library }));
        }
        let word = |gui: &mut Gui, up: bool| {
            on_now_playing(gui, up);
            gui.app.dj_keyword = up.then(String::new);
        };
        let picker = |gui: &mut Gui, up: bool| {
            on_now_playing(gui, up);
            gui.app.dj_panel.sources = up.then(Default::default);
        };
        let hands: [fn(&mut Gui, bool); 5] =
            [sheet, |gui, up| gui.app.filtering = up, |gui, up| gui.servers.drop_open = up, word, picker];
        let waiting = |hold: fn(&mut Gui, bool)| {
            let (mut gui, pid) = reaching_nas();
            answers(&mut gui, &pid);
            hold(&mut gui, true);
            attic_lists(&mut gui, &[]);
            let words = said(&gui).map(str::to_string);
            assert!(words.is_some(), "it is said meanwhile");
            for _ in 0..3 {
                next_frame(&mut gui);
            }
            assert_eq!((gui.app.session.server_id.as_str(), said(&gui)), (pid.as_str(), words.as_deref()));
            gui
        };
        for hold in hands {
            let mut gui = waiting(hold);
            hold(&mut gui, false);
            // The next frame still has the last one's caret.
            for _ in 0..2 {
                next_frame(&mut gui);
            }
            assert_eq!(gui.app.session.server_id, ATTIC);
        }

        let mut gui = waiting(hands[1]);
        attic_lists(&mut gui, &[(3, "Nas")]);
        next_frame(&mut gui);
        hands[1](&mut gui, false);
        next_frame(&mut gui);
        assert!(gui.app.session.peer.is_some(), "listed again, it stays");
        assert_eq!(said(&gui), None, "and nothing is said of it");

        // A filter left open behind Now Playing is typed in by nobody: the session
        // stayed for as long as that was up.
        let mut gui = waiting(hands[1]);
        on_now_playing(&mut gui, true);
        assert!(gui.app.filtering);
        next_frame(&mut gui);
        assert_eq!(gui.app.session.server_id, ATTIC);

        // Nor did a link half typed in Add torrent keep it, and the rest of the
        // link were the player's keys.
        let link = |gui: &mut Gui, up: bool| {
            use super::super::torrent::{Row, TorAct};
            use ratatui::crossterm::event::{KeyCode, KeyEvent};
            if up {
                gui.act(Act::Nav(super::super::TORRENT_NAV));
                next_frame(gui);
                gui.act(Act::Tor(TorAct::Stop(Row::Magnet)));
                next_frame(gui);
                assert!(gui.ui.caret_at().is_some(), "the link box has the keys");
            } else {
                super::super::handle_key(gui, KeyEvent::from(KeyCode::Esc));
                next_frame(gui);
            }
        };
        let mut gui = waiting(link);
        link(&mut gui, false);
        next_frame(&mut gui);
        assert_eq!(gui.app.session.server_id, ATTIC);

        let mut gui = waiting(hands[2]);
        let office = saved_at(&gui, "http://office.local:3000");
        switch_to(&mut gui, office);
        next_frame(&mut gui);
        assert_eq!(gui.app.session.server_id, "http://office.local:3000", "the user had gone elsewhere");
    }

    /// What was asked of it before its parent's list came, it refuses: "not
    /// found: api/" stood on the line in the place of why, or that it is connected
    /// after all. All else that the App says is news as ever, an error too: a song
    /// from elsewhere that does not play was hidden for as long as the session
    /// waited.
    #[test]
    fn what_a_server_shared_no_longer_refuses_does_not_cover_why_the_session_leaves() {
        use crate::tui::app::{Message, MessageKind};
        let _en = english();
        let _scratch = Scratch::new("gui-delisted-refuses");
        let line = |gui: &Gui| gui.note().map(|(words, _)| words).unwrap_or_default();
        let app_says = |gui: &mut Gui, text: &str, kind| {
            gui.app.message = Some(Message { text: text.into(), kind });
            next_frame(gui);
        };
        let (mut gui, pid) = reaching_nas();
        gui.servers.drop_open = true;
        attic_lists(&mut gui, &[]);
        let why = said(&gui).expect("it is said meanwhile").to_string();
        deliver(&mut gui, failed(&pid, "not found: api/"));
        next_frame(&mut gui);
        assert_eq!(gui.app.message.as_ref().map(|m| m.text.as_str()), Some("not found: api/"), "it was refused");
        assert_eq!(line(&gui), why);

        app_says(&mut gui, "repeat: one", MessageKind::Info);
        assert_eq!(line(&gui), "repeat: one");
        gui.pressed();
        app_says(&mut gui, "shuffle: on", MessageKind::Info);
        assert_eq!(line(&gui), "shuffle: on", "and what the next press says");
        gui.pressed();
        deliver(&mut gui, failed(&pid, "not found: api/v1/ping"));
        next_frame(&mut gui);
        assert_eq!(line(&gui), why, "it stands again, whatever was pressed meanwhile");
        app_says(&mut gui, "connection lost", MessageKind::Error);
        assert_eq!(line(&gui), "! connection lost", "an error that is none of its answers");

        gui.servers.drop_open = false;
        next_frame(&mut gui);
        assert_eq!(gui.app.session.server_id, ATTIC);
        assert_ne!(line(&gui), why, "the parent is being reached");
        app_says(&mut gui, "no such song", MessageKind::Error);
        assert_eq!(line(&gui), "! no such song", "an error is news again");

        // It answers after all: it is to be left as before. What a room asks for
        // there it refuses, and what is saved there.
        let (mut gui, pid) = reaching_nas();
        gui.servers.drop_open = true;
        attic_lists(&mut gui, &[]);
        deliver(&mut gui, Event::Connected { server: ATTIC.into(), id: pid, username: None, token: None, ping: Box::default() });
        let its_folder = |effect: Effect| match effect {
            Effect::Api(ask @ ApiCmd::Browse { .. }) => Some(ask),
            _ => None,
        };
        let folder = gui.pending.drain(..).find_map(its_folder).expect("its folder is asked for");
        next_frame(&mut gui);
        let of_the_app = |gui: &Gui| gui.app.message.as_ref().map(|m| m.text.clone()).unwrap_or_default();
        assert!(of_the_app(&gui).starts_with("connected to Nas"), "{:?}", gui.app.message);
        assert_eq!((said(&gui), line(&gui).as_str()), (Some(why.as_str()), why.as_str()));
        let refused = |ask: ApiCmd, why: &str| Event::Failed { ask: Box::new(ask), why: why.into() };
        deliver(&mut gui, refused(folder, "not found: api/v1/file-explorer"));
        next_frame(&mut gui);
        assert_eq!((of_the_app(&gui).as_str(), line(&gui).as_str()), ("not found: api/v1/file-explorer", why.as_str()));
        let playlist = ApiCmd::SavePlaylist { name: "Road trip".into(), files: Vec::new() };
        deliver(&mut gui, refused(playlist, "not found: api/v1/playlist/save"));
        next_frame(&mut gui);
        assert_eq!(line(&gui), "! not found: api/v1/playlist/save", "a playlist that was not saved");

        // Where the App says nothing of an answer, what it said last stays the
        // news it was, the next time too.
        app_says(&mut gui, "shuffle: on", MessageKind::Info);
        let long_gone = ApiCmd::Browse { path: String::new(), generation: gui.app.session_gen() + 1 };
        deliver(&mut gui, refused(long_gone, "too late"));
        for words in ["shuffle: off", "shuffle: on"] {
            app_says(&mut gui, words, MessageKind::Info);
            assert_eq!(line(&gui), words);
        }

        // Its search.
        use super::super::search::tests::{key, type_search};
        gui.servers.drop_open = false;
        type_search(&mut gui, "moon");
        key(&mut gui, ratatui::crossterm::event::KeyCode::Enter);
        gui.servers.drop_open = true;
        let (seq, generation) = (gui.app.search_seq, gui.app.session_gen());
        let why_not = "not found: api/v1/db/search";
        deliver(&mut gui, Event::SearchFailed { query: "moon".into(), seq, generation, why: why_not.into() });
        next_frame(&mut gui);
        assert_eq!((of_the_app(&gui).as_str(), line(&gui).as_str()), (why_not, why.as_str()));

        // The room's own nav row, which empties its filter, clears the line; so
        // does a pasted code that fails, behind the filter.
        (gui.servers.drop_open, gui.app.filtering) = (false, true);
        let here = gui.active;
        gui.act(Act::Nav(here));
        assert_eq!((said(&gui), gui.app.filtering), (None, true));
        next_frame(&mut gui);
        assert_eq!(said(&gui), Some(why.as_str()), "the nav row pressed");
        let dial = crate::quickconnect::testing::sample_id();
        gui.servers.pending_dial = Some(dial.clone());
        deliver(&mut gui, Event::TunnelFailed { id: dial, rejected: false, why: "no answer".into() });
        assert_eq!((said(&gui), gui.servers.pending_dial.is_none()), (None, true));
        next_frame(&mut gui);
        assert_eq!(said(&gui), Some(why.as_str()), "a code's dial failed");

        // Its own tunnel turned the guest ticket away, and its parent has none.
        let (mut gui, pid) = reaching_a_peer_directly();
        let peer = config::PeerEntry { parent: ATTIC.into(), id: 3, name: "Nas".into(), missing: false, hidden: false };
        gui.config.servers.push(ServerEntry { url: pid.clone(), peer: Some(peer), ..Default::default() });
        config::save(&gui.config).unwrap();
        gui.servers.drop_open = true;
        attic_lists(&mut gui, &[]);
        assert_eq!(said(&gui), Some(why.as_str()));
        deliver(&mut gui, turned_away());
        next_frame(&mut gui);
        assert_eq!(line(&gui), "Renewing access to Nas\u{2026}");
        deliver(&mut gui, failed(&pid, "not found: api/"));
        next_frame(&mut gui);
        assert_eq!(line(&gui), why, "said again");
    }

    /// The Stats page and the Admin rooms stand down with the server they were
    /// opened on, and what was open there went with a session that left by
    /// itself. The page's list has the user's hands as a window has; the page at
    /// rest has not. (A room's dialog and field: src/gui/admin.rs.)
    #[test]
    fn what_the_stats_page_has_open_has_the_users_hands() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        let _en = english();
        let mut gui = two_server_gui();
        // A host no name server knows: the page opened reaches nobody.
        gui.app.session.server = "http://host.invalid:3000".into();
        gui.app.session.server_id = "http://host.invalid:3000".into();
        gui.act(Act::Screen(Screen::Stats));
        assert!(gui.stats.page.is_some() && !hands_full(&gui));
        super::super::handle_key(&mut gui, KeyEvent::from(KeyCode::Char('p')));
        assert!(hands_full(&gui), "the period list is up");
        super::super::handle_key(&mut gui, KeyEvent::from(KeyCode::Esc));
        assert!(gui.screen == Screen::Stats && !hands_full(&gui));
    }

    /// attic's Edit form is up when its list comes without Nas, and the
    /// address saved there is another. What waited to leave Nas had both under
    /// the old one, and was let go as if the user had gone elsewhere: the session
    /// stayed on a server that nobody shares.
    #[test]
    fn a_session_that_waits_to_leave_goes_to_its_parents_new_address() {
        let _en = english();
        let _scratch = Scratch::new("gui-delisted-edited");
        let new = "http://attic.lan:3000";
        let (mut gui, pid) = reaching_nas();
        answers(&mut gui, &pid);
        let at = saved_at(&gui, ATTIC);
        open_edit(&mut gui, at);
        attic_lists(&mut gui, &[]);
        let words = said(&gui).expect("it is said").to_string();
        next_frame(&mut gui);
        assert_eq!(gui.app.session.server_id, pid, "the form has the keys");
        gui.servers.form.as_mut().unwrap().server = new.into();
        submit_form(&mut gui);
        // The next frame still has the form's caret.
        for _ in 0..2 {
            next_frame(&mut gui);
        }
        assert_eq!((gui.app.session.server_id.as_str(), &gui.app.session.peer), (new, &None));
        deliver(&mut gui, Event::Connected { server: new.into(), id: new.into(), username: None, token: None, ping: Box::default() });
        assert_eq!(said(&gui), Some(words.as_str()));
    }

    /// An admin who takes a server off and adds it again hands it another
    /// number. It is the same server, and shared: the session goes on there,
    /// in the folder it was in. The old number, which nothing lists, was saved
    /// as a server of one's own at every way out, the first of the list.
    #[test]
    fn a_server_added_again_under_another_number_is_gone_on_with() {
        let _en = english();
        let _scratch = Scratch::new("gui-renumbered");
        let (mut gui, pid) = reaching_nas();
        answers(&mut gui, &pid);
        gui.app.path = "music/Air".into();
        attic_lists(&mut gui, &[(9, "Nas")]);
        assert_eq!(said(&gui), None, "it is shared");
        next_frame(&mut gui);
        assert_eq!(gui.app.session.server_id, config::peer_identity(ATTIC, 9));
        assert_eq!(gui.app.session.peer, Some((ATTIC.to_string(), 9)));
        assert_eq!(gui.app.path, "music/Air");
        assert_eq!(own_ones(), 2);

        // One of the same name that was there before is another server.
        let (mut gui, pid) = reaching_nas();
        answers(&mut gui, &pid);
        attic_lists(&mut gui, &[(3, "Nas"), (5, "Nas")]);
        attic_lists(&mut gui, &[(5, "Nas")]);
        next_frame(&mut gui);
        assert_eq!(gui.app.session.server_id, ATTIC);

        // Quitting on one that is not saved any more.
        let (mut gui, pid) = reaching_nas();
        answers(&mut gui, &pid);
        gui.config.servers.retain(|e| e.url != pid);
        config::save(&gui.config).unwrap();
        crate::tui::remember(&gui.app).unwrap();
        assert_eq!(own_ones(), 2);
    }

    /// What named it by its old number asked attic for one that it does not
    /// list: a song queued from it was skipped, Auto DJ stopped, and the player
    /// opened on another server than the default. It all goes by the new one at
    /// once, though the session waits; and until that has gone over too, the
    /// server is called by its name, where the header said
    /// "mstream+peer://3@http://attic.local:3000".
    #[test]
    fn all_that_is_kept_of_a_server_follows_it_to_its_new_number() {
        let _en = english();
        let _scratch = Scratch::new("gui-renumbered-kept");
        let (mut gui, pid) = reaching_nas();
        answers(&mut gui, &pid);
        config::set_default_server(&mut gui.config, Some(&pid));
        config::save(&gui.config).unwrap();
        let row = |peer: Option<i64>, path: &str| crate::tui::app::Queued {
            dj: None,
            origin: crate::tui::app::Origin { server: ATTIC.into(), peer },
            track: crate::api::types::Track { filepath: path.into(), metadata: Default::default() },
        };
        gui.app.queue.items = vec![row(Some(3), "music/a.mp3"), row(None, "music/b.mp3"), row(Some(4), "music/c.mp3")];
        gui.app.dj_server = Some(pid.clone());
        let nas = order(&gui).iter().position(|&i| gui.config.servers[i].url == pid).unwrap();
        light(&mut gui, nas);
        gui.servers.drop_open = true;
        gui.prefs_unsaved = None;
        attic_lists(&mut gui, &[(9, "Nas")]);
        let now = config::peer_identity(ATTIC, 9);
        assert_eq!(gui.servers.lit.as_deref(), Some(&*now), "the light of Manage servers");
        let numbers: Vec<Option<i64>> = gui.app.queue.items.iter().map(|item| item.origin.peer).collect();
        assert_eq!(numbers, [Some(9), None, Some(4)]);
        assert_eq!(gui.app.dj_server.as_deref(), Some(&*now));
        assert_eq!(config::load().unwrap().default_server.as_deref(), Some(&*now));
        // Written once they have rested, which a pass that stood still for
        // that long has done: written now, the file has them either way.
        gui.flush_prefs();
        let saved = config::load().unwrap().player.autodj_server;
        assert_eq!(saved.as_deref(), Some(&*now), "and Auto DJ's server is saved");
        for _ in 0..3 {
            next_frame(&mut gui);
            assert_eq!(gui.app.session.server_id, pid, "the menu is open");
            let shown = gui.app.server_display();
            assert!(shown.starts_with("Nas via ") && !shown.contains("mstream+peer"), "{shown}");
        }
        gui.servers.drop_open = false;
        next_frame(&mut gui);
        assert_eq!(gui.app.session.server_id, now);
        assert!(gui.app.server_display().starts_with("Nas via "));
    }

    /// Forget left the session on the server just forgotten; Hide did where
    /// that one was down. What each says was covered by the switch it made,
    /// and gone as the parent answered.
    #[test]
    fn hide_and_forget_go_to_the_parent_first_whatever_the_session_is_at() {
        let _en = english();
        let _scratch = Scratch::new("gui-forget-browsed");
        let (mut gui, pid) = reaching_nas();
        answers(&mut gui, &pid);
        let at = saved_at(&gui, &pid);
        remove_server(&mut gui, at);
        assert_eq!(gui.app.session.server_id, ATTIC);
        let left = config::load().unwrap().servers;
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(left.iter().all(|e| e.peer.is_none()), "Nas went, and no other: {left:?}");
        answers(&mut gui, ATTIC);
        assert_eq!(said(&gui), Some(&*t!("gui.srv.removed", server = "Nas")));

        let hidden = || {
            let (mut gui, pid) = reaching_nas();
            deliver(&mut gui, failed(&pid, "no answer"));
            let at = saved_at(&gui, &pid);
            set_hidden(&mut gui, at, true);
            assert_eq!(gui.app.session.server_id, ATTIC);
            assert!(gui.config.servers[saved_at(&gui, &pid)].peer.as_ref().unwrap().hidden);
            gui
        };
        let mut gui = hidden();
        answers(&mut gui, ATTIC);
        assert_eq!(said(&gui), Some(&*t!("gui.srv.hidden_note")));
        // attic does not answer, and is up later: that is news of its own.
        let mut gui = hidden();
        deliver(&mut gui, failed(ATTIC, "no answer"));
        retry(&mut gui);
        answers(&mut gui, ATTIC);
        assert_eq!(said(&gui), None);

        // Pressed with Nas' own Connect still out, which fails behind it.
        type Leaves = fn(&mut Gui, usize);
        let leaves: [(Leaves, String); 2] = [
            (|gui, at| set_hidden(gui, at, true), t!("gui.srv.hidden_note").to_string()),
            (remove_server, t!("gui.srv.removed", server = "Nas").to_string()),
        ];
        for (leave, words) in leaves {
            let (mut gui, pid) = reaching_nas();
            let at = saved_at(&gui, &pid);
            leave(&mut gui, at);
            deliver(&mut gui, failed(&pid, "no answer"));
            answers(&mut gui, ATTIC);
            assert_eq!(said(&gui), Some(words.as_str()));
        }
    }

    /// The browsed server's parent is not in the list any more, so there is
    /// nowhere to go first. That holds up neither: the server is parked, or
    /// goes from the list, each says so, and the session stays where it is.
    #[test]
    fn hide_and_forget_do_their_part_where_there_is_no_parent_to_go_to() {
        let _en = english();
        let _scratch = Scratch::new("gui-forget-no-parent");
        for forget in [false, true] {
            let (mut gui, pid) = reaching_nas();
            answers(&mut gui, &pid);
            gui.config.servers.retain(|e| e.url != ATTIC);
            config::save(&gui.config).unwrap();
            let at = saved_at(&gui, &pid);
            if forget {
                remove_server(&mut gui, at);
                assert_eq!(said(&gui), Some(&*t!("gui.srv.removed", server = "Nas")));
            } else {
                set_hidden(&mut gui, at, true);
                assert_eq!(said(&gui), Some(&*t!("gui.srv.hidden_note")));
            }
            let saved = config::load().unwrap().servers;
            let nas = saved.iter().find(|e| e.url == pid).and_then(|e| e.peer.as_ref());
            assert_eq!(nas.map(|peer| peer.hidden), (!forget).then_some(true), "{saved:?}");
            assert_eq!((gui.app.session.server_id.as_str(), gui.app.connected), (pid.as_str(), true));
            assert!(connects(&gui).is_empty(), "{:?}", gui.pending);
        }
    }

    /// With settings that could not be read any more neither was done, and the
    /// line said why only until the server that the session was on its way to had
    /// answered: the parent, which both go to themselves, or one picked before.
    #[test]
    fn a_hide_or_a_forget_that_was_not_saved_is_said_once_the_server_gone_to_is_up() {
        let _en = english();
        let _scratch = Scratch::new("gui-hide-unsaved");
        let office = "http://office.local:3000";
        type Verb = fn(&mut Gui, usize);
        let verbs: [(&str, Verb, Option<&str>); 6] = [
            ("hide", |gui, at| set_hidden(gui, at, true), None),
            ("forget", remove_server, None),
            ("hide", |gui, at| set_hidden(gui, at, true), Some(office)),
            ("show", |gui, at| set_hidden(gui, at, false), Some(office)),
            ("forget", remove_server, Some(office)),
            ("make default", make_default, Some(office)),
        ];
        for (what, verb, picked) in verbs {
            for tries in [1, 2] {
                let (mut gui, nas) = reaching_nas();
                answers(&mut gui, &nas);
                if let Some(id) = picked {
                    let at = saved_at(&gui, id);
                    switch_to(&mut gui, at);
                }
                // Not before the switch: the place in the server that is left
                // would wait in the same words.
                let words = unreadable();
                let at = saved_at(&gui, &nas);
                verb(&mut gui, at);
                let what = format!("{what}, {picked:?} picked, {tries} tries");
                assert_eq!(line(&mut gui), Some(crate::kit::warned(&words)), "{what}: at the press");
                let to = picked.unwrap_or(ATTIC);
                assert_eq!(gui.servers.switching.as_deref(), Some(to), "{what}");
                if tries > 1 {
                    deliver(&mut gui, failed(to, "no answer"));
                    assert_ne!(line(&mut gui), Some(crate::kit::warned(&words)), "{what}: its own failure is newer");
                    retry(&mut gui);
                }
                answers(&mut gui, to);
                assert_eq!(line(&mut gui), Some(crate::kit::warned(&words)), "{what}: once it is up");
            }
        }
    }

    /// Pressed once more with the settings whole again, it is done. What was in
    /// the way of the first press waited still, and was said of it as the server
    /// gone to had answered.
    #[test]
    fn what_was_saved_at_the_second_press_is_not_called_unsaved() {
        let _en = english();
        let _scratch = Scratch::new("gui-saved-late");
        type Verb = fn(&mut Gui, usize);
        let verbs: [(&str, Verb, Option<&str>); 3] = [
            ("hide", |gui, at| set_hidden(gui, at, true), None),
            ("forget", remove_server, None),
            ("make default", make_default, Some("http://office.local:3000")),
        ];
        for (what, verb, picked) in verbs {
            let (mut gui, nas) = reaching_nas();
            answers(&mut gui, &nas);
            if let Some(id) = picked {
                let at = saved_at(&gui, id);
                switch_to(&mut gui, at);
            }
            let whole = config::load().unwrap();
            let words = unreadable();
            let at = saved_at(&gui, &nas);
            verb(&mut gui, at);
            assert_eq!(line(&mut gui), Some(crate::kit::warned(&words)), "{what}");
            config::save(&whole).unwrap();
            let at = saved_at(&gui, &nas);
            verb(&mut gui, at);
            let to = gui.servers.switching.clone().expect("a server is gone to");
            answers(&mut gui, &to);
            assert_eq!(said(&gui), None, "{what}: saved at the second press");
        }
    }

    /// A room whose row goes with the last session gives way to Files as the next
    /// one is up, or as the Library is up again. It took what the line had just
    /// been told with it.
    #[test]
    fn what_the_line_is_told_as_a_server_is_up_outlasts_the_room_that_goes() {
        use super::super::{
            DISCOVER_NAV, FILES_NAV, LAST_PLAYED_NAV, MOST_PLAYED_NAV, PEER_RECS_NAV, PLAYLISTS_NAV, RATED_NAV, SONIC_NAV,
        };
        let _en = english();
        let _scratch = Scratch::new("gui-room-goes");
        // The settings cannot be read any more, and a connected server is picked:
        // in the room, or on a screen over it, some of which have no such line.
        for room in [PLAYLISTS_NAV, LAST_PLAYED_NAV, MOST_PLAYED_NAV, RATED_NAV, DISCOVER_NAV, PEER_RECS_NAV, SONIC_NAV] {
            for over in [Screen::Library, Screen::NowPlaying] {
                let (mut gui, nas) = reaching_nas();
                let at = saved_at(&gui, ATTIC);
                switch_to(&mut gui, at);
                answers(&mut gui, ATTIC);
                let offers = &mut gui.app.capabilities;
                (offers.discovery, offers.discovery_path, offers.discovery_p2p) = (true, true, true);
                (offers.discovery_taste, offers.discovery_p2p_peers) = (3, 1);
                gui.act(Act::Nav(room));
                assert_eq!(gui.active, room);
                gui.act(Act::Screen(over));
                let words = unreadable();
                let at = saved_at(&gui, &nas);
                switch_to(&mut gui, at);
                assert!(line(&mut gui).is_some_and(|line| line.starts_with("reaching")), "{:?}", gui.note);
                answers(&mut gui, &nas);
                gui.reopen_room();
                assert_eq!(line(&mut gui), Some(crate::kit::warned(&words)), "room {room}, {over:?}");
                gui.act(Act::Screen(Screen::Library));
                gui.settle_room();
                assert_eq!(gui.active, FILES_NAV, "room {room} goes");
                assert_eq!(line(&mut gui), Some(crate::kit::warned(&words)), "room {room}, {over:?}");
            }
        }
        // The session leaves a server that is shared no longer, whose Sonic path
        // the parent has not.
        let (mut gui, nas) = reaching_nas();
        answers(&mut gui, &nas);
        gui.app.capabilities.discovery_path = true;
        gui.act(Act::Nav(SONIC_NAV));
        attic_lists(&mut gui, &[]);
        let words = said(&gui).expect("it is said").to_string();
        next_frame(&mut gui);
        assert_eq!((gui.app.session.server_id.as_str(), gui.active), (ATTIC, SONIC_NAV));
        answers(&mut gui, ATTIC);
        gui.reopen_room();
        assert_eq!((gui.active, line(&mut gui)), (FILES_NAV, Some(words)));
    }

    /// One line, of the form's fields, stood under every window of the
    /// servers, whose keys are others. And what a lost pairing code said was
    /// cut in the note line before it came to what to do.
    #[test]
    fn each_servers_window_names_its_own_keys_and_the_words_fit_in_every_language() {
        let codes = crate::setup::LANGS.map(|(code, _)| code);
        let Some(code) = crate::setup::tests::in_own_process(&codes) else { return };
        let mut gui = two_server_gui();
        let peer = config::PeerEntry { parent: ATTIC.into(), id: 3, name: "Nas".into(), missing: true, hidden: false };
        gui.config.servers.push(ServerEntry { url: config::peer_identity(ATTIC, 3), peer: Some(peer), ..Default::default() });
        let mut lines = Vec::new();
        for (act, key) in [
            (Act::SrvAdd, "srv_choose"),
            (Act::FormMethod(1), "srv_quick"),
            (Act::SrvEdit(ATTIC.into()), "form"),
            (Act::FormCancel, ""),
            (Act::SrvRemove("http://office.local:3000".into()), "srv_confirm"),
        ] {
            gui.act(act);
            if !key.is_empty() {
                lines.push((key, tips(&gui).into_owned()));
            }
        }
        assert!(lines[3].1.contains(&*t!("gui.srv.act_remove")), "{code}: {lines:?}");
        gui.act(Act::SrvRemove(config::peer_identity(ATTIC, 3)));
        let forget = tips(&gui).into_owned();
        assert!(forget.contains(&*t!("gui.srv.act_forget")), "{code}: {forget}");
        gui.act(Act::SrvConfirm(false));
        // A form that was sent has the keys of the code's window: Esc.
        let sent = [FormStage::Direct, FormStage::QuickConnect].map(|stage| {
            open_add(&mut gui);
            let form = gui.servers.form.as_mut().unwrap();
            (form.stage, form.submitting) = (stage, true);
            tips(&gui).into_owned()
        });
        gui.act(Act::FormCancel);
        gui.servers.qr = Some(Qr { code: "ABCD-EFGH".into(), lines: Vec::new(), art: None, label: "Barn".into() });
        lines.push(("srv_qr", tips(&gui).into_owned()));
        assert!(sent.iter().all(|line| *line == lines[4].1), "{code}: {sent:?}");
        let room = usize::from(super::super::MIN_W) - 1;
        for (i, (key, line)) in lines.iter().enumerate() {
            assert!(!line.contains("gui.") && crate::kit::width(line) <= room, "{code}, {key}: {line}");
            assert!(lines[..i].iter().all(|(_, other)| other != line), "{code}: {key} says what another says: {line}");
        }
        // The bar has 30 cells for a note, two of them the "! ".
        let gone = no_code();
        assert!(gone.contains(&*t!("gui.srv.method_qc")), "{code}: {gone}");
        for words in [gone, t!("gui.srv.signin_unsaved").to_string()] {
            assert!(!words.contains("gui.") && crate::kit::width(&words) <= 28, "{code}: {words}");
        }
    }

    /// A parent that is a Quick Connect server whose code is gone cannot be
    /// gone to. The line says that, and is not written over by the next frame
    /// or by the reason the session was to leave.
    #[test]
    fn a_parent_without_its_pairing_code_keeps_the_session_where_it_is() {
        let _en = english();
        let _scratch = Scratch::new("gui-delisted-no-code");
        let parent = crate::quickconnect::testing::sample_id();
        let pid = config::peer_identity(&parent, 3);
        let mut gui = two_server_gui();
        let peer = config::PeerEntry { parent: parent.clone(), id: 3, name: "Shed".into(), missing: false, hidden: false };
        gui.config.servers.push(entry(&parent, None));
        gui.config.servers.push(ServerEntry { url: pid.clone(), peer: Some(peer), ..Default::default() });
        gui.config_ok = true;
        config::save(&gui.config).unwrap();
        gui.app.session = crate::tui::app::Session {
            server: BRIDGE.into(),
            server_id: pid.clone(),
            peer: Some((parent.clone(), 3)),
            ..Default::default()
        };
        deliver(&mut gui, Event::FederationPeers { parent, peers: Some(Vec::new()) });
        next_frame(&mut gui);
        assert!(said(&gui).is_some_and(|words| words.starts_with("Shed: ")), "{:?}", gui.note);
        for _ in 0..2 {
            next_frame(&mut gui);
            assert_eq!(gui.app.session.server_id, pid);
            assert_eq!(gui.note, Some((no_code(), true)));
        }
        // Hidden, it stays there too, for the same reason.
        gui.note = None;
        let at = saved_at(&gui, &pid);
        set_hidden(&mut gui, at, true);
        assert_eq!(gui.app.session.server_id, pid);
        assert_eq!(said(&gui), Some(no_code().as_str()));
    }

    /// attic, its connected server Nas, the Quick Connect server barn and
    /// office, saved. `id` was open in a folder, with "moon" searched, and it
    /// has signed the user out: the form that asked is put away. `direct`: it
    /// was read over its own tunnel, which asks nobody to sign in, and went
    /// down there.
    fn down_after_a_search(id: &str, direct: bool) -> Gui {
        use crate::api::types::{SearchGroup, SearchResults};
        use crate::tui::app::Action;
        let (code, barn) = crate::quickconnect::testing::code_for(1);
        let nas = config::peer_identity(ATTIC, 3);
        let peer = config::PeerEntry { parent: ATTIC.into(), id: 3, name: "Nas".into(), missing: false, hidden: false };
        let servers = vec![
            entry(ATTIC, Some("paul")),
            ServerEntry { peer: Some(peer), ..entry(&nas, None) },
            entry(&barn, None),
            entry("http://office.local:3000", None),
        ];
        let config = Config { servers, ..Default::default() };
        config::save(&config).unwrap();
        let mut credentials = config::Credentials::default();
        config::store_token(&mut credentials, ATTIC, Some("at".into()));
        config::store_token(&mut credentials, &barn, Some("bt".into()));
        config::store_pairing(&mut credentials, &barn, Some(code));
        config::save_credentials(&credentials).unwrap();
        let mut gui = Gui::new(config, true, App::new(None, None, None));
        super::super::refresh_book(&mut gui);

        let at = saved_at(&gui, id);
        switch_to(&mut gui, at);
        let mut server = ATTIC;
        if id == barn {
            server = BRIDGE;
            deliver(&mut gui, Event::TunnelUp { id: barn, local_url: BRIDGE.into(), local_token: "lt".into() });
        }
        deliver(&mut gui, Event::Connected { server: server.into(), id: id.into(), username: None, token: None, ping: Box::default() });
        if direct {
            deliver(&mut gui, Event::TunnelUp { id: nas.clone(), local_url: BRIDGE.into(), local_token: "lt".into() });
            deliver(&mut gui, Event::Retargeted { identity: nas, server: BRIDGE.into(), token: Some("guest-T1".into()) });
            assert!(gui.app.session_is_direct());
        }
        gui.app.path = "music/Air".into();
        (gui.app.query, gui.app.editing_query) = ("moon".into(), true);
        gui.app.handle_action(Action::Submit);
        let found = SearchResults { artists: vec![SearchGroup { name: "Moon Parade".into(), ..Default::default() }], ..Default::default() };
        let generation = gui.app.session_gen();
        deliver(&mut gui, Event::SearchResults { query: "moon".into(), results: Box::new(found), generation });
        assert!(gui.app.search_hits.is_some());

        if direct {
            gui.app.connected = false;
        } else {
            let token = gui.app.session.token.clone();
            deliver(&mut gui, Event::Unauthorized { token });
            assert!(gui.servers.form.is_some());
            gui.act(Act::FormCancel);
        }
        assert!(!gui.app.connected && gui.servers.form.is_none());
        gui.pending.clear();
        gui
    }

    /// The Connects waiting to go out: where to, and with which token.
    fn asked_with(gui: &Gui) -> Vec<(&str, Option<&str>)> {
        gui.pending
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::Connect { server, token, .. }) => Some((server.as_str(), token.as_deref())),
                _ => None,
            })
            .collect()
    }

    /// The server one was on, chosen again in the menu or in the Servers room
    /// while it was down, was a switch to itself: what had been searched there
    /// went, and the folder, where Try again keeps both. It is Try again, with
    /// the sign-in saved for it: for a server of one's own, for a Quick
    /// Connect server, whose session stands at a port of this run where its
    /// entry has no address, and for a connected server, by its parent, which
    /// may have been read over its own tunnel to the last. And the pick asks
    /// for the sign-in, though the form for it was put away.
    #[test]
    fn the_server_one_is_on_chosen_again_while_it_is_down_is_tried_again() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        let _en = english();
        let _scratch = Scratch::new("gui-chosen-again");
        let (_, barn) = crate::quickconnect::testing::code_for(1);
        let nas = config::peer_identity(ATTIC, 3);
        type Chooses = fn(&mut Gui, usize);
        let ways: [(&str, Chooses); 3] = [
            ("the menu", |gui, at| {
                gui.act(Act::SrvSwitch(gui.config.servers[at].url.clone()));
            }),
            ("make default", |gui, at| {
                gui.act(Act::SrvDefault(gui.config.servers[at].url.clone()));
            }),
            ("Enter in Manage servers", |gui, at| {
                (gui.active, gui.settings_room) = (super::super::SETTINGS_NAV, Some(SettingsRoom::Servers));
                gui.servers.cursor = order(gui).iter().position(|stored| *stored == at).unwrap();
                handle_key(gui, KeyEvent::from(KeyCode::Enter));
            }),
        ];
        let servers = [
            (ATTIC, false, ATTIC, "at"),
            (barn.as_str(), false, BRIDGE, "bt"),
            (nas.as_str(), false, ATTIC, "at"),
            (nas.as_str(), true, ATTIC, "at"),
        ];
        for (id, direct, server, token) in servers {
            for (way, choose) in ways {
                let what = format!("{id}, direct: {direct}, {way}");
                let mut gui = down_after_a_search(id, direct);
                let at = saved_at(&gui, id);
                choose(&mut gui, at);
                assert_eq!(gui.app.searched(), Some("moon"), "{what}");
                assert!(gui.app.search_hits.is_some() && !gui.app.search.entries.is_empty(), "{what}: its rows");
                assert_eq!(gui.app.path, "music/Air", "{what}");
                assert_eq!(asked_with(&gui), [(server, Some(token))], "{what}");
                assert_eq!(gui.servers.switching.as_deref(), Some(id), "{what}");
                assert!(said(&gui).is_some_and(|words| words.starts_with("reaching ")), "{what}: {:?}", gui.note);
                deliver(&mut gui, Event::NeedsLogin { server: server.into(), id: id.into(), token: Some(token.into()) });
                assert!(signs_in_at(&gui, id), "{what}: the form is up");
            }
        }
    }

    /// What was searched is one server's and one account's. Another server
    /// chosen while the session is down, the same one saved with another
    /// account since, or one re-addressed whose session stayed at the old
    /// address, begins with nothing of it. Nor does a server whose edit signs
    /// in as somebody else, or one connected to it.
    #[test]
    fn another_server_or_another_account_keeps_nothing_of_a_session_that_is_down() {
        let _en = english();
        let _scratch = Scratch::new("gui-chosen-another");
        type Finds = fn(&mut Gui) -> usize;
        let others: [(&str, Finds); 4] = [
            ("another server", |gui| saved_at(gui, "http://office.local:3000")),
            ("one of attic's", |gui| saved_at(gui, &config::peer_identity(ATTIC, 3))),
            ("another account", |gui| {
                let at = saved_at(gui, ATTIC);
                gui.config.servers[at].username = Some("ann".into());
                at
            }),
            ("another address", |gui| {
                gui.app.session.server = "http://attic.lan:3000".into();
                saved_at(gui, ATTIC)
            }),
        ];
        for (what, other) in others {
            let mut gui = down_after_a_search(ATTIC, false);
            let at = other(&mut gui);
            gui.act(Act::SrvSwitch(gui.config.servers[at].url.clone()));
            assert_eq!((gui.app.searched(), gui.app.path.as_str()), (None, ""), "{what}");
            assert!(gui.app.search_hits.is_none(), "{what}");
            assert_eq!(asked_with(&gui).len(), 1, "{what}");
        }
        for id in [ATTIC.to_string(), config::peer_identity(ATTIC, 3)] {
            let mut gui = down_after_a_search(&id, false);
            let (url, username, token) = (ATTIC.to_string(), Some("ann".to_string()), Some("ann's".to_string()));
            apply_outcome(&mut gui, Outcome { url, username, token, self_signed: false, switch: false, editing: Some(ATTIC.into()), result: Ok(()) });
            assert_eq!((gui.app.searched(), gui.app.path.as_str()), (None, ""), "{id} edited");
            assert!(gui.app.search_hits.is_none(), "{id} edited");
            assert_eq!(asked_with(&gui), [(ATTIC, Some("ann's"))], "{id} edited");
            assert_eq!(gui.app.session.username.as_deref(), Some("ann"), "{id} edited");

            // Nor where the name alone is edited, which signs in nowhere, of
            // a server that only does not answer: its token stands.
            let mut gui = down_after_a_search(&id, false);
            gui.app.session.token = Some("at".into());
            let at = saved_at(&gui, ATTIC);
            open_edit(&mut gui, at);
            gui.servers.form.as_mut().unwrap().username = "ann".into();
            submit_form(&mut gui);
            assert!(gui.servers.form.is_none(), "{id}: saved at once");
            assert_eq!((gui.app.searched(), gui.app.path.as_str()), (None, ""), "{id}, the name");
            assert_eq!(asked_with(&gui), [(ATTIC, Some("at"))], "{id}, the name");
            assert_eq!(gui.app.session.username.as_deref(), Some("ann"), "{id}, the name");
        }
    }

    /// The folder a server was left in is the account's that was there. Saved
    /// with another one, by an edit with its password or of the name alone, of
    /// its address too, or as it is added again, it opened in the last one's,
    /// and so did a server connected to it. An address edited alone keeps the
    /// folder that is open.
    #[test]
    fn a_server_saved_with_another_account_opens_in_none_of_the_last_ones_folders() {
        let _en = english();
        let _scratch = Scratch::new("gui-another-accounts-folder");
        let moved = "http://attic.lan:3000";
        let signed_in = |gui: &mut Gui, editing: Option<&str>| {
            let outcome = Outcome {
                url: ATTIC.into(),
                username: Some("ann".into()),
                token: Some("ann's".into()),
                self_signed: false,
                switch: editing.is_none(),
                editing: editing.map(str::to_string),
                result: Ok(()),
            };
            apply_outcome(gui, outcome);
        };
        let edited = |gui: &mut Gui, server: &str, username: &str| {
            let at = saved_at(gui, ATTIC);
            open_edit(gui, at);
            let form = gui.servers.form.as_mut().unwrap();
            (form.server, form.username) = (server.into(), username.into());
            submit_form(gui);
        };
        type Saves<'a> = &'a dyn Fn(&mut Gui);
        let ways: [(&str, Saves, &str); 5] = [
            ("with the password", &|gui| signed_in(gui, Some(ATTIC)), ""),
            ("the name alone", &|gui| edited(gui, ATTIC, "ann"), ""),
            ("the name and the address", &|gui| edited(gui, moved, "ann"), ""),
            ("added again", &|gui| signed_in(gui, None), ""),
            ("the address alone", &|gui| edited(gui, moved, "paul"), "music/Air"),
        ];
        for id in [ATTIC.to_string(), config::peer_identity(ATTIC, 3)] {
            for (way, saves, opens_in) in ways {
                let mut gui = down_after_a_search(&id, false);
                let left_in = |gui: &Gui| gui.config.servers.iter().filter(|s| s.last_path.is_some()).count();
                config::set_last_path(&mut gui.config, ATTIC, "music/Moon");
                config::set_last_path(&mut gui.config, &config::peer_identity(ATTIC, 3), "music/Sun");
                config::save(&gui.config).unwrap();
                assert_eq!(left_in(&gui), 2);
                saves(&mut gui);
                assert_eq!(asked_with(&gui).len(), 1, "{id}, {way}: {:?}", gui.pending);
                assert_eq!(gui.app.path, opens_in, "{id}, {way}");
                assert_eq!(left_in(&gui), if opens_in.is_empty() { 0 } else { 2 }, "{id}, {way}: saved of both");
            }
        }
    }

    /// Chosen once more before it has answered, a server was asked twice. The
    /// ask that is out is waited for, one the player made by itself too. Added
    /// again meanwhile, with another password, it is asked with the new token:
    /// what the old one is answered is nobody's.
    #[test]
    fn a_server_on_its_way_that_is_chosen_again_is_asked_once() {
        let _en = english();
        let _scratch = Scratch::new("gui-chosen-twice");
        let mut gui = down_after_a_search(ATTIC, false);
        let at = saved_at(&gui, ATTIC);
        gui.act(Act::SrvSwitch(gui.config.servers[at].url.clone()));
        assert_eq!(asked_with(&gui), [(ATTIC, Some("at"))]);
        gui.pending.clear();
        for waited_for in [true, false] {
            if !waited_for {
                (gui.servers.switching, gui.note) = (None, None);
            }
            gui.act(Act::SrvSwitch(gui.config.servers[at].url.clone()));
            assert!(gui.pending.is_empty() && gui.app.connecting, "{:?}", gui.pending);
            assert_eq!(gui.servers.switching.as_deref(), Some(ATTIC));
            assert!(gui.note.is_some());
        }

        let (url, username, token) = (ATTIC.to_string(), Some("paul".to_string()), Some("at2".to_string()));
        apply_outcome(&mut gui, Outcome { url, username, token, self_signed: false, switch: true, editing: None, result: Ok(()) });
        assert_eq!(asked_with(&gui), [(ATTIC, Some("at2"))]);
        assert_eq!((gui.app.searched(), gui.app.path.as_str()), (Some("moon"), "music/Air"));
        deliver(&mut gui, Event::NeedsLogin { server: ATTIC.into(), id: ATTIC.into(), token: Some("at".into()) });
        assert!(gui.servers.form.is_none() && gui.app.connecting);
    }

    /// A sign-in's box for a certificate that nobody vouches for goes into the
    /// session as it is sent. Where the server that answers is not saved,
    /// nothing else knows of it: dropped there, the sign-in went well, and all
    /// that was asked after it was refused.
    #[test]
    fn a_sign_in_at_a_server_that_is_not_saved_keeps_the_trust_it_was_sent_with() {
        let _en = english();
        let elsewhere = "https://attic.lan:3000";
        for trusted in [true, false] {
            let mut gui = two_server_gui();
            gui.app.connected = false;
            let session = &mut gui.app.session;
            (session.server, session.server_id, session.self_signed) = (elsewhere.into(), elsewhere.into(), !trusted);
            deliver(&mut gui, Event::NeedsLogin { server: elsewhere.into(), id: elsewhere.into(), token: None });
            let form = gui.servers.form.as_mut().expect("the form");
            (form.username, form.self_signed, form.password) = ("paul".into(), trusted, "pw".into());
            submit_form(&mut gui);
            let sent = |e: &Effect| matches!(e, Effect::Api(ApiCmd::Login { self_signed, .. }) if *self_signed == trusted);
            assert!(gui.pending.iter().any(sent), "{:?}", gui.pending);
            let (server, id) = (elsewhere.to_string(), elsewhere.to_string());
            let (username, token) = (Some("paul".into()), Some("new".into()));
            deliver(&mut gui, Event::Connected { server, id, username, token, ping: Box::default() });
            assert_eq!(gui.app.session.server_id, elsewhere);
            assert_eq!(gui.app.session.self_signed, trusted);
        }
    }

    #[test]
    fn version_replies_land_in_the_room_labels() {
        let mut gui = two_server_gui();
        gui.servers.versions.insert("http://attic.local:3000".into(), Probe::Pending);
        gui.servers
            .tx
            .clone()
            .send(Reply::Version {
                key: "http://attic.local:3000".into(),
                version: Some("5.13.2".into()),
            })
            .unwrap();
        poll(&mut gui);
        assert_eq!(gui.servers.version_label("http://attic.local:3000"), "v5.13.2");
        assert_eq!(gui.servers.version_label("http://office.local:3000"), "—");
    }

    #[test]
    fn the_settings_row_opens_the_room_and_esc_walks_back() {
        let _en = english();
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut gui = two_server_gui();
        gui.active = super::super::SETTINGS_NAV;
        gui.act(Act::Row(super::super::ROW_MANAGE));
        assert!(gui.settings_room == Some(SettingsRoom::Servers));
        let all = draw(&mut gui).join("\n");
        assert!(all.contains(&t!("gui.srv.title").to_string()));

        let handled =
            handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(handled, Some(false));
        assert!(gui.settings_room != Some(SettingsRoom::Servers), "Esc closes the room");
    }

    #[test]
    fn the_manage_room_lets_go_of_the_keys_on_the_now_playing_screen() {
        use super::super::Screen;
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        // The room's keys ran under the Now Playing screen: Enter there
        // switched servers instead of playing the queue row in hand.
        let mut gui = two_server_gui();
        gui.queue_open = false;
        gui.active = super::super::SETTINGS_NAV;
        open_room(&mut gui);
        gui.act(Act::SrvRow(1));
        gui.act(super::super::Act::Screen(Screen::NowPlaying));
        super::super::handle_key(&mut gui, KeyEvent::from(KeyCode::Enter));
        assert!(gui.servers.switching.is_none(), "Enter on the screen switches nothing");
        super::super::handle_key(&mut gui, KeyEvent::from(KeyCode::Esc));
        assert_eq!(gui.screen, Screen::Library, "Esc leaves the screen, not the hidden room");
        assert!(gui.in_settings_room(SettingsRoom::Servers), "which stands where it was");
    }

    /// The queue panel had been given the keys, and the room took them: "d",
    /// for the song in hand, made a server the default and switched to it.
    /// Until Esc gives them back they are the panel's.
    #[test]
    fn the_manage_room_leaves_the_queue_its_keys() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent};
        let _en = english();
        let _scratch = Scratch::new("gui-manage-queue");
        let mut gui = two_server_gui();
        gui.config_ok = true;
        config::save(&gui.config).unwrap();
        (gui.active, gui.settings_room) = (super::super::SETTINGS_NAV, Some(SettingsRoom::Servers));
        for name in ["a", "b", "c"] {
            gui.app.push_queue(crate::api::types::Track { filepath: format!("music/{name}.mp3"), metadata: Default::default() });
        }
        draw(&mut gui);
        let press = |gui: &mut Gui, code: KeyCode| super::super::handle_key(gui, KeyEvent::from(code));
        gui.act(Act::QueueRow(0));
        press(&mut gui, KeyCode::Down);
        press(&mut gui, KeyCode::Char('d'));
        assert_eq!(gui.app.queue.items.len(), 2, "the song is out");
        assert_eq!((gui.config.default_server.as_deref(), gui.app.session.server_id.as_str()), (None, ATTIC));
        press(&mut gui, KeyCode::Esc);
        assert!(gui.in_settings_room(SettingsRoom::Servers) && gui.servers.cursor == 0, "the room is as it was");
        press(&mut gui, KeyCode::Down);
        assert_eq!(gui.servers.cursor, 1, "and has its keys again");
    }
}
