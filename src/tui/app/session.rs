//! The way in: the [`Session`], and the flow that seats one.
//!
//! Three paths lead here — a saved session reconnecting, an address a
//! shell's form sends, a pairing code dialled into a tunnel — and each was
//! maintaining five parallel identity fields on App by hand (audit #56).
//! [`Session`] is those five as one value, and the flow that writes them
//! lives next to it. The forms themselves are the shell's (`gui::servers`).

use rust_i18n::t;

use super::{ASKING_ROOMS, App, Effect, RENEWALS_IN_A_ROW, RoomAsks, SearchNode, Tab};
use crate::tui::worker::{ApiCmd, AudioCmd, Event};

/// Which server this session is talking to, as one value.
///
/// These five travelled as parallel fields on [`App`] — written together by
/// three different connect paths, read separately everywhere else, and every
/// fix had to remember all of them (audit #56).
#[derive(Debug, Default)]
pub struct Session {
    /// Where this session's requests and stream URLs go. For a Quick Connect
    /// session that is the loopback bridge, which lives and dies with the
    /// process — see [`Session::server_id`] for the part worth remembering.
    pub server: String,
    /// What the current server is remembered as: the same URL for a direct
    /// connection, a `mstream+iroh://` identity for a tunnel.
    pub server_id: String,
    /// Pairing code for the tunnel this session is using, if any. Held so it
    /// can be saved alongside the session — without it, a remembered tunnel
    /// server cannot be reached again.
    pub tunnel_code: Option<String>,
    pub token: Option<String>,
    pub username: Option<String>,
    /// Trust this server's own TLS certificate. Seated from the saved
    /// entry's flag; every client the workers build for this session
    /// carries it.
    pub self_signed: bool,
    /// A federated peer session: the parent's identity, and the peer's
    /// row id on it. `server` and `token` are then the parent's, and
    /// `server_id` the peer's own identity (contract clauses 26–27).
    pub peer: Option<(String, i64)>,
}

impl App {
    pub(super) fn begin(&mut self) -> Vec<Effect> {
        // A tunnel server — or a peer reached through one — has no address
        // until its tunnel is up: connect through the bridge when it is,
        // open it first when it is not. The worker keeps a tunnel open for
        // as long as it is asked to, whichever session is current
        // (contract clause 38).
        // A peer whose own tunnel is up is browsed through it — plain
        // paths, the guest token — rather than through the parent's
        // proxies (contract clause 27).
        self.connecting_direct = None;
        self.signing_in = false;
        // The tunnel waited for until now may be the last server's: up later,
        // it would have this one's token sent through it.
        self.pending_tunnel = None;
        if let Some(effects) = self.connect_direct() {
            return effects;
        }
        let transport = self.session_transport().to_string();
        if crate::quickconnect::is_tunnel_id(&transport) {
            let credential = self.session.tunnel_code.clone().or_else(|| {
                self.servers
                    .iter()
                    .find(|s| crate::config::same_server(&s.id, &transport))
                    .and_then(|s| s.pairing.clone())
            });
            let Some(credential) = credential else {
                // Remembered, but the code that reaches it is gone — deleted
                // credentials, or a config copied without them.
                self.unpaired = std::mem::take(&mut self.session.server_id);
                self.clear_pending();
                self.error(t!("conn.code_gone"));
                return Vec::new();
            };
            self.connecting = true;
            return self.connect_through(&transport, credential);
        }
        if self.session.server.is_empty() {
            return Vec::new(); // no server is picked yet
        }
        self.connecting = true;
        vec![Effect::Api(ApiCmd::Connect {
            server: self.session.server.clone(),
            identity: self.identity_or_server(),
            token: self.session.token.clone(),
            self_signed: self.session.self_signed,
            peer: self.session.peer.as_ref().map(|(_, id)| *id),
            local_token: None,
        })]
    }

    /// The server the session is for, or was until its pairing code was found
    /// gone: whose the folder in hand is, and the token and the account, but
    /// for a peer's, which are its parent's.
    fn last_server(&self) -> &str {
        if self.session.server_id.is_empty() { &self.unpaired } else { &self.session.server_id }
    }

    /// Try the session's server again — the GUI's "Try again" on a server
    /// that would not answer (multi-server contract, clause 13: the
    /// selection stood, the server is the thing that failed, so nothing is
    /// re-adopted). A no-op while a session is up or a connect is out.
    pub(crate) fn reconnect(&mut self) -> Vec<Effect> {
        if self.connected || self.connecting {
            return Vec::new();
        }
        self.message = None;
        self.begin()
    }

    /// Whether `chosen`, a saved server's session, is the one there is over
    /// again: the same server, by the same account, at the same address. What
    /// is held of it stands then (multi-server contract, clause 13); with
    /// anything else it may be another person's. The address is the one thing
    /// a server re-addressed in Settings keeps of its old self. At a tunnel it
    /// tells nothing: the port there is this run's alone, and what is saved of
    /// a Quick Connect server has no address.
    pub(crate) fn is_chosen_again(&self, chosen: &Session) -> bool {
        let session = &self.session;
        let row = |session: &Session| session.peer.as_ref().map(|(_, row)| *row);
        let at_a_tunnel =
            chosen.server.is_empty() || self.session_on_peer_bridge() || self.tunnel_at(&session.server).is_some();
        crate::config::same_server(self.last_server(), &chosen.server_id)
            && session.username == chosen.username
            && row(session) == row(chosen)
            && (at_a_tunnel || crate::config::same_server(&session.server, &chosen.server))
    }

    /// The session goes on with what is saved of its server now
    /// ([`App::is_chosen_again`]), for [`App::reconnect`] to ask with, and
    /// sheds nothing. A Connect that is out was asked with all of it, or is
    /// nobody's from here on.
    pub(crate) fn take_as_saved(&mut self, saved: Session) {
        let session = &self.session;
        let as_asked = session.token == saved.token
            && session.self_signed == saved.self_signed
            && session.tunnel_code == saved.tunnel_code;
        if self.connecting && as_asked {
            return;
        }
        self.connecting = false;
        self.session = saved;
    }

    /// Whether the peer the session is for can be read over its own tunnel:
    /// that is up, and the guest ticket good for all that is known of it.
    /// One refused or run out would only be answered with a 401, and the
    /// parent renews it meanwhile (contract clause 27).
    fn own_way_open(&self) -> bool {
        let Some((parent, _)) = &self.session.peer else { return false };
        let pid = &self.session.server_id;
        let ends = self.direct_ticket(pid).and_then(|ticket| ticket.expires_at);
        matches!(self.tunnels.get(pid), Some(super::TunnelState::Up { .. }))
            && self.direct_ready(pid, parent)
            && ends.is_none_or(|ends| std::time::SystemTime::now() < ends)
    }

    /// Whether it serves the session just now, too. A tunnel that has lost its
    /// way and dials again has each read wait for seconds, and a move made
    /// onto it all that is pressed meanwhile, where the parent's proxies
    /// answer at once. So no session is opened there, and none moved, before it
    /// is connected.
    fn own_way_serves(&self) -> bool {
        let connected = crate::quickconnect::TunnelStatus::Connected;
        let tunnel = self.tunnels.get(&self.session.server_id);
        matches!(tunnel, Some(super::TunnelState::Up { status, .. }) if *status == connected) && self.own_way_open()
    }

    /// The session has an address, by its Connected or by a move: whether
    /// that is a peer's own tunnel's.
    pub(super) fn note_the_seat(&mut self) {
        self.seated_direct = self.session_is_direct() || self.session_on_peer_bridge();
    }

    /// Whether the session is still at the port of a peer's tunnel that was
    /// let go: nothing answers there, or another server whose tunnel was
    /// handed the port since. Where that is the parent's, the address alone
    /// would do; how the session was seated tells, whatever became of the
    /// ticket it was seated with.
    pub(super) fn at_a_port_let_go(&self) -> bool {
        if self.session.peer.is_none() || self.session_is_direct() {
            return false;
        }
        let anothers = |(id, _): (&str, &str)| !crate::config::same_server(id, self.session_transport());
        self.seated_direct
            || self.session_on_peer_bridge()
            || self.tunnel_at(&self.session.server).is_some_and(anothers)
    }

    /// Once a tick: the move that a peer's session is due, asked of where it
    /// stands and not of what went wrong (contract clause 27). At a port let
    /// go it goes to the peer's own tunnel, where that serves, or to the
    /// parent's proxies; at the proxies, to the peer's own tunnel. The events
    /// that open or shut a way move it as they come: this makes the move that
    /// failed, or had nowhere to go yet, again. One that failed waits for its
    /// rung of the tunnels' ladder, one that could not be sent for the next
    /// tick.
    pub(super) fn move_when_due(&mut self, now: crate::clock::Instant) -> Option<Effect> {
        let own_way = self.own_way_serves();
        let due = self.connected && (self.at_a_port_let_go() || own_way && !self.session_is_direct());
        if !due {
            return None;
        }
        let waits = self
            .move_retry
            .as_ref()
            .is_some_and(|retry| now.duration_since(retry.failed_at) < super::tunnel_retry_delay(retry.failures));
        if waits || self.moves_out > 0 {
            return None;
        }
        if own_way {
            let pid = self.session.server_id.clone();
            self.retarget_to_direct(&pid)
        } else {
            self.retarget_to_proxy()
        }
    }

    /// A move of the session's is answered. Whether that still counts: not
    /// where the session was seated once more after it was asked. The worker
    /// went where that Connected says as it was told of it, whatever move it
    /// had made before ([`ApiCmd::Seat`]).
    pub(super) fn move_answered(&mut self) -> bool {
        self.moves_out = self.moves_out.saturating_sub(1);
        let void = self.moves_void > 0;
        self.moves_void = self.moves_void.saturating_sub(1);
        !void
    }

    /// A move of the session's failed: one more rung before the next. Whether
    /// it is the first since the session last moved, or was seated.
    pub(super) fn move_failed(&mut self) -> bool {
        let failed_at = crate::clock::Instant::now();
        let retry = self.move_retry.get_or_insert(super::TunnelRetry { failed_at, failures: 0 });
        retry.failures += 1;
        retry.failed_at = failed_at;
        retry.failures == 1
    }

    /// The Connect for a peer session over the peer's own tunnel; `None`
    /// when it rides the parent instead ([`App::own_way_serves`]). The session
    /// keeps its parent's address until the tunnel has answered: a Connect
    /// that fails leaves Try again one that outlives the tunnel.
    fn connect_direct(&mut self) -> Option<Vec<Effect>> {
        if !self.own_way_serves() {
            return None;
        }
        let pid = self.session.server_id.clone();
        let Some(super::TunnelState::Up { local_url, local_token, .. }) = self.tunnels.get(&pid) else {
            return None;
        };
        let (local_url, local_token) = (local_url.clone(), local_token.clone());
        let guest = self.direct_ticket(&pid)?.guest_token.clone();
        self.connecting_direct = Some(guest.clone());
        self.connecting = true;
        Some(vec![Effect::Api(ApiCmd::Connect {
            server: local_url,
            identity: pid,
            token: Some(guest),
            self_signed: false,
            peer: None,
            local_token: Some(local_token),
        })])
    }

    /// Whether a `NeedsLogin` is the peer's own, to the guest token `token`
    /// that the session's Connect over its tunnel carried. Nobody signs in
    /// there: a password would go to another operator's server (contract
    /// clause 27).
    pub(crate) fn guest_turned_away(&self, token: &Option<String>) -> bool {
        !self.connected && token.is_some() && *token == self.connecting_direct
    }

    /// Whether a `NeedsLogin` for `id` asks the user to sign in: it answers
    /// the server picked, and the token the session has. What the shell's own
    /// form sent, it knows by itself (`gui::servers`). Any other is of a
    /// server left before it answered.
    pub(crate) fn wants_sign_in(&self, id: &str, token: &Option<String>) -> bool {
        !self.connected && self.is_picked(id) && *token == self.session.token
    }

    /// Whether `id` is the server the session is for. A Connected of any other
    /// is a server's that was left before it answered, unless it is a pasted
    /// code's, which the shell knows by its number (`gui::servers`).
    pub(crate) fn is_picked(&self, id: &str) -> bool {
        crate::config::same_server(id, &self.identity_or_server())
    }

    /// The peer's wall answered 401 to `guest`: its ticket is refused, where
    /// that is the one in hand and no newer one, which nobody refused.
    ///
    /// `waited` for, the next tick asks the parent for another where the one
    /// in hand is refused, now or before; but one 401 comes for each read
    /// that was out, and with the ask for that very refusal out already no
    /// second one follows it. Refused as the session was to move onto it, it
    /// keeps the gap: asked at once, the parent would mint without end for a
    /// peer that takes none of them.
    pub(super) fn refuse_ticket(&mut self, pid: &str, guest: &str, waited: bool) {
        let Some(state) = self.direct.get_mut(pid) else { return };
        let Some(ticket) = &state.ticket else { return };
        let before = state.refused.as_ref() == Some(&ticket.ticket);
        if ticket.guest_token == guest {
            state.refused = Some(ticket.ticket.clone());
        }
        if waited && !(before && state.asking) {
            state.last_ask = None;
        }
    }

    /// Whether the session's reads went over `pid`'s own tunnel, now gone,
    /// and nothing moves it yet. One let go under a refused ticket is off
    /// `tunnels` before the worker says it is closed; the address the
    /// session is still at tells.
    fn left_behind_by(&self, pid: &str) -> bool {
        self.session_on_peer_bridge()
            && crate::config::same_server(pid, &self.session.server_id)
            && (self.session_is_direct() || self.moves_out == 0)
    }

    /// Whether the session waits for its own server: its Connect is out, or
    /// the sign-in that the shell's form sent for it.
    fn is_asking(&self) -> bool {
        self.connecting || self.signing_in
    }

    /// Whether a Connected as `id` is of a server left before it answered:
    /// the one picked since is still asked, or signed in at, and what the
    /// session is, its answer says.
    pub(crate) fn overtaken(&self, id: &str) -> bool {
        self.is_asking() && !self.is_picked(id)
    }

    /// Whether `tab`'s room waits for an answer: a search out waits in the
    /// Search tab, whatever its pane says.
    pub(super) fn room_waits(&self, tab: Tab) -> bool {
        match tab {
            Tab::Files => self.files.loading,
            Tab::Library => self.library.loading,
            Tab::Search => self.search.loading || self.search_out,
            _ => false,
        }
    }

    /// Whether a 401 to `token` ends the session, and a sign-in is asked for:
    /// the token is the one it has, or none, as where it connected without an
    /// account; and it is no guest's, which is renewed through the parent
    /// (contract clause 27).
    pub(crate) fn signed_out_by(&self, token: &Option<String>) -> bool {
        self.connected && (token.is_none() || *token == self.session.token) && !self.session_on_peer_bridge()
    }

    /// A token the session does not have was refused: one it has left, or
    /// another server's. It is as good as it was, and only the rooms that
    /// wait on one it has left are asked again, with the one it has. Which
    /// that was the room does not know for sure: the worker may have moved
    /// before it said so.
    fn refused_behind(&mut self) -> Vec<Effect> {
        // Its own refused too: they are asked once it is renewed.
        let renewing = self.room_asks.lapsed.contains(&true);
        for (lapsed, token) in self.room_asks.lapsed.iter_mut().zip(&self.room_asks.tokens) {
            *lapsed |= *token != self.session.token;
        }
        if renewing { Vec::new() } else { self.ask_lapsed_rooms() }
    }

    /// The session's guest token was refused: what the rooms wait for is
    /// asked again once it has a better one (contract clause 27).
    pub(super) fn guest_lapsed(&mut self) -> Vec<Effect> {
        self.room_asks.lapsed = ASKING_ROOMS.map(|tab| self.room_waits(tab));
        let pid = self.session.server_id.clone();
        if let Some(guest) = self.session.token.clone() {
            self.refuse_ticket(&pid, &guest, true);
        }
        let what = self.server_name_of(&pid);
        if self.room_asks.renewals >= RENEWALS_IN_A_ROW && self.end_lapsed_waits(&t!("conn.not_renewed", server = what)) {
            return Vec::new();
        }
        self.info(t!("conn.renewing", server = what));
        if self.moves_out > 0 {
            return Vec::new();
        }
        let Some((parent, _)) = self.session.peer.clone() else { return Vec::new() };
        // The next tick asks for the ticket. With a good one in hand, its
        // move failed: again, or its tunnel is on its way up, and moves the
        // session itself. With none to be had, the parent's proxies.
        let effect = if self.direct_ready(&pid, &parent) {
            self.retarget_to_direct(&pid)
        } else if self.ticket_due(&pid, &parent, std::time::SystemTime::now()) {
            None
        } else {
            self.retarget_to_proxy()
        };
        effect.into_iter().collect()
    }

    /// The session has moved: what waited through the renewal is asked again,
    /// and the line that said it was being renewed goes.
    pub(super) fn access_renewed(&mut self) -> Vec<Effect> {
        self.take_renewing_down();
        let mut effects = self.ask_lapsed_rooms();
        if !effects.is_empty() {
            self.room_asks.renewals += 1;
        }
        // An album's credit is no room's, and has its one time more.
        effects.extend(self.album_credit_renewed());
        effects
    }

    /// The line that says the session's access is being renewed goes, where
    /// it still stands.
    fn take_renewing_down(&mut self) {
        let renewing = || t!("conn.renewing", server = self.server_name_of(&self.session.server_id));
        if self.message.as_ref().is_some_and(|message| message.text == renewing()) {
            self.message = None;
        }
    }

    /// Each room that waits through a renewal asked for what it waits for,
    /// once: where it is now, which is where the first ask was for.
    fn ask_lapsed_rooms(&mut self) -> Vec<Effect> {
        let lapsed = std::mem::take(&mut self.room_asks.lapsed);
        let waiting: Vec<Tab> = ASKING_ROOMS
            .into_iter()
            .zip(lapsed)
            .filter(|(tab, lapsed)| *lapsed && self.room_waits(*tab))
            .map(|(tab, _)| tab)
            .collect();
        waiting
            .into_iter()
            .filter_map(|tab| match tab {
                Tab::Files => Some(self.ask_folder(self.folder_waited_for())),
                Tab::Search if self.search_out => {
                    let query = self.searched()?.to_string();
                    Some(self.ask_search(query))
                }
                Tab::Search => match self.search_node() {
                    SearchNode::Library(node) => Some(self.ask_library(node.clone(), Tab::Search)),
                    _ => None,
                },
                _ => Some(self.ask_library(self.library_node().clone(), Tab::Library)),
            })
            .collect()
    }

    /// The folder Files waits for, where it waits.
    fn folder_waited_for(&self) -> String {
        if self.opening { self.opening_path() } else { self.path.clone() }
    }

    /// `ask` came to nothing. Where it is what a room waits for, that wait
    /// ends, no other, and why is said. One for a place since left, or of a
    /// server since left, says nothing. What no room waits for is said
    /// always: a playlist not saved, or not renamed.
    pub(super) fn ask_failed(&mut self, ask: ApiCmd, why: String) {
        let waited = match ask {
            ApiCmd::Browse { path, generation } => {
                let waited = generation == self.session_gen
                    && self.files.loading
                    && path.trim_matches('/') == self.folder_waited_for().trim_matches('/');
                if waited {
                    self.end_room_wait(Tab::Files);
                }
                waited
            }
            // A list opened out of a search's rows: the search has answered.
            ApiCmd::Library { node, dest: Tab::Search, generation } => {
                let waited = generation == self.session_gen
                    && self.search.loading
                    && self.search_stack.wants(&SearchNode::Library(node));
                if waited {
                    self.search.loading = false;
                }
                waited
            }
            ApiCmd::Library { node, generation, .. } => {
                let waited =
                    generation == self.session_gen && self.library.loading && self.library_stack.wants(&node);
                if waited {
                    self.end_room_wait(Tab::Library);
                }
                waited
            }
            ApiCmd::Journey { start, end, length } => self.journey_failed(&start, &end, length),
            ApiCmd::DiscoveryProbe => self.discovery_probe_failed(),
            ApiCmd::SonicRandom { generation, .. } => generation == self.session_gen,
            _ => true,
        };
        if waited {
            self.error(why);
        }
    }

    /// `tab`'s room waits no longer, and nothing came: a folder's way in is
    /// undone, and a mood's choice.
    fn end_room_wait(&mut self, tab: Tab) {
        self.pane_for_mut(tab).loading = false;
        match tab {
            Tab::Files => self.undo_browse(),
            Tab::Search => self.search_out = false,
            _ => self.put_back_moods(),
        }
    }

    /// Whether anything still out may renew the session's access: the
    /// parent's answer, a move, or a tunnel on its way up.
    pub(super) fn renewal_coming(&self) -> bool {
        let Some((parent, _)) = &self.session.peer else { return false };
        let pid = &self.session.server_id;
        self.moves_out > 0
            || self.direct.get(pid).is_some_and(|state| state.asking)
            || [pid, parent].into_iter().any(|id| matches!(self.tunnels.get(id), Some(super::TunnelState::Dialling)))
    }

    /// No renewal: the rooms that waited for one end as they do when their
    /// ask fails, and `why` is said. False where none waited.
    pub(super) fn end_lapsed_waits(&mut self, why: &str) -> bool {
        self.album_credit_not_renewed();
        let lapsed = std::mem::take(&mut self.room_asks.lapsed);
        let mut ended = false;
        for (tab, lapsed) in ASKING_ROOMS.into_iter().zip(lapsed) {
            if !lapsed || !self.room_waits(tab) {
                continue;
            }
            ended = true;
            self.end_room_wait(tab);
        }
        if ended {
            // The next press has its renewals before it.
            self.room_asks.renewals = 0;
            self.error(why);
        }
        ended
    }

    /// Rooms that wait for a renewal nothing out will bring do not wait for
    /// ever: the parent cannot be asked, or its answer led to no move. Where
    /// none waits any longer nothing went wrong for anyone, and the line that
    /// says it is being renewed goes, but for a row held for it.
    pub(super) fn end_waits_for_no_renewal(&mut self) {
        let Some((parent, _)) = self.session.peer.clone() else { return };
        if self.renewal_coming() {
            return;
        }
        self.album_credit_not_renewed();
        if self.room_asks.lapsed == [false; 3] {
            if self.connected && self.tunnel_wait.is_none() {
                self.take_renewing_down();
            }
            return;
        }
        let why = match self.tunnels.get(&parent) {
            Some(super::TunnelState::Down { why, .. }) => format!("{}: {why}", self.server_name_of(&parent)),
            _ => t!("conn.not_renewed", server = self.server_name_of(&self.session.server_id)).to_string(),
        };
        self.end_lapsed_waits(&why);
    }

    /// The session moving onto the browsed peer's own tunnel: the same
    /// identity, a new address and token, nothing else (clause 27).
    fn retarget_to_direct(&mut self, pid: &str) -> Option<Effect> {
        let Some(super::TunnelState::Up { local_url, local_token, .. }) = self.tunnels.get(pid) else {
            return None;
        };
        let guest = self.direct_ticket(pid)?.guest_token.clone();
        let effect = Effect::Api(ApiCmd::Retarget {
            identity: pid.to_string(),
            session: self.seated_as.clone(),
            server: local_url.clone(),
            token: Some(guest),
            self_signed: false,
            peer: None,
            local_token: Some(local_token.clone()),
        });
        self.moves_out += 1;
        Some(effect)
    }

    /// The session moving back onto the parent's proxies, however the
    /// parent is reached.
    fn retarget_to_proxy(&mut self) -> Option<Effect> {
        let (parent, id) = self.session.peer.clone()?;
        let reach = self.reach(&super::Origin { server: parent, peer: None }).ok()?;
        self.moves_out += 1;
        Some(Effect::Api(ApiCmd::Retarget {
            identity: self.session.server_id.clone(),
            session: self.seated_as.clone(),
            server: reach.base,
            token: reach.token,
            self_signed: reach.self_signed,
            peer: Some(id),
            local_token: reach.local_token,
        }))
    }

    /// The edit just saved is of the server whose session is up, or of the
    /// parent of its peer: `saved`, from the book. The session goes on where
    /// it is, with the token and the trust that are saved now, once that has
    /// answered to them. A peer read over its own tunnel has its guest's, and
    /// no other. Nor is the new token shown to the address that a session was
    /// left at as its server's was edited: it is another server's, perhaps.
    pub(crate) fn take_up_the_edit(&mut self, saved: &super::KnownServer) -> Option<Effect> {
        let trust = saved.self_signed && !crate::quickconnect::is_tunnel_id(&saved.id);
        let as_it_was = self.session.token == saved.token && self.session.self_signed == trust;
        if as_it_was || self.session_is_direct() || self.session_on_peer_bridge() {
            return None;
        }
        let (server, local_token) = self.sign_in_address(&saved.id)?;
        if !crate::config::same_server(&server, &self.session.server) {
            return None;
        }
        self.session.self_signed = trust;
        self.moves_out += 1;
        Some(Effect::Api(ApiCmd::Retarget {
            identity: self.session.server_id.clone(),
            session: self.seated_as.clone(),
            server,
            token: saved.token.clone(),
            self_signed: trust,
            peer: self.session.peer.as_ref().map(|(_, id)| *id),
            local_token,
        }))
    }

    /// Connect the session through the tunnel under `transport`: at once
    /// when it is up, after opening it when it is not — `TunnelUp` then
    /// finishes the job.
    fn connect_through(&mut self, transport: &str, credential: String) -> Vec<Effect> {
        match self.tunnels.get(transport) {
            Some(super::TunnelState::Up { .. }) => self.connect_over_tunnel(transport),
            Some(super::TunnelState::Dialling) => {
                self.pending_tunnel = Some(transport.to_string());
                Vec::new()
            }
            _ => {
                self.pending_tunnel = Some(transport.to_string());
                self.tunnels.insert(transport.to_string(), super::TunnelState::Dialling);
                vec![Effect::Api(ApiCmd::TunnelOpen { id: transport.to_string(), credential: credential.into() })]
            }
        }
    }

    /// The Connect for a session whose transport tunnel is up.
    fn connect_over_tunnel(&mut self, transport: &str) -> Vec<Effect> {
        let Some(super::TunnelState::Up { local_url, local_token, .. }) = self.tunnels.get(transport)
        else {
            return Vec::new();
        };
        let (local_url, local_token) = (local_url.clone(), local_token.clone());
        self.session.server = local_url.clone();
        vec![Effect::Api(ApiCmd::Connect {
            server: local_url,
            identity: self.identity_or_server(),
            token: self.session.token.clone(),
            // Plain http on loopback: TLS trust never comes up.
            self_signed: false,
            peer: self.session.peer.as_ref().map(|(_, id)| *id),
            local_token: Some(local_token),
        })]
    }

    /// What the session is filed under: its identity, or its address for a
    /// server that has no other.
    fn identity_or_server(&self) -> String {
        if self.session.server_id.is_empty() {
            self.session.server.clone()
        } else {
            self.session.server_id.clone()
        }
    }

    /// The saved server `old` was re-addressed as `new` (the servers room's
    /// edit; multi-server clause 1): every reference the App holds follows,
    /// the session's own identity, or its peer's parent, and all the others
    /// ([`App::rename_kept`]).
    ///
    /// True where the caller has to connect the session anew. None is up: it
    /// did not answer at the old address, or its Connect is still out, asked
    /// under the name it had, whose answer is nobody's now, and nothing waits
    /// for it. Or it is read over the peer's own tunnel, which goes by the
    /// old name and is let go with it; or a move onto that or off it is still
    /// out, whose answer names the old one too.
    pub(crate) fn rename_server(&mut self, old: &str, new: &str) -> bool {
        self.rename_kept(old, new);
        let picked = self.session.server_id.clone();
        if let Some(renamed) = crate::config::renamed_identity(&picked, old, new) {
            self.session.server_id = renamed;
        }
        if let Some((parent, _)) = self.session.peer.as_mut()
            && let Some(renamed) = crate::config::renamed_identity(parent, old, new)
        {
            *parent = renamed;
        }
        let renamed = self.session.server_id != picked;
        let down = renamed && !self.connected;
        self.connecting &= !down;
        self.signing_in &= !down;
        down || renamed && (self.session_on_peer_bridge() || self.moves_out > 0)
    }

    /// The parent of the connected server `old` lists it as `new` now, under
    /// another number (multi-server clause 22): all that is kept of it follows
    /// ([`App::rename_kept`]). The session does not: its reads name the number
    /// it was seated with, so it goes over by a switch, once the user's hands
    /// are free (`gui::servers::hand_over`).
    ///
    /// A row that waits for access to be renewed is not renewed as the old one,
    /// and is played as the new.
    pub(crate) fn renumbered(&mut self, old: &str, new: &str) -> Vec<Effect> {
        self.rename_kept(old, new);
        // The saved list has the new one alone by now, and it is of one name
        // with the old.
        if crate::config::same_server(&self.session.server_id, old) {
            self.session_name = Some(self.server_name_of(new));
        }
        match self.tunnel_wait.take_if(|wait| crate::config::same_server(&wait.id, old)) {
            Some(wait) => self.play_row_resuming(wait.index),
            None => Vec::new(),
        }
    }

    /// `old` goes by `new` in all that names a server but the session: the
    /// queued rows' origins and the plays owed under them, the DJ's server and
    /// Play from's home, Auto DJ's seed rows (auto-dj clause 66), the lane's
    /// marks of them (decision 39) and the waveforms in hand.
    fn rename_kept(&mut self, old: &str, new: &str) {
        let rename = |id: &mut String| {
            if let Some(renamed) = crate::config::renamed_identity(id, old, new) {
                *id = renamed;
            }
        };
        let follow = |origin: &mut super::Origin| {
            if let Some((server, peer)) = crate::config::renamed_row(&origin.server, origin.peer, old, new) {
                *origin = super::Origin { server, peer };
            }
        };
        for item in &mut self.queue.items {
            follow(&mut item.origin);
        }
        self.queue.touch();
        for owed in &mut self.stats.outbox {
            follow(&mut owed.origin);
            // A parent lets a play go by whose number it does not list.
            owed.play.peer_id = owed.origin.peer;
        }
        if let Some(session) = self.stats.session.as_mut() {
            follow(&mut session.origin);
        }
        let backoff = std::mem::take(&mut self.stats.backoff);
        self.stats.backoff = backoff
            .into_iter()
            .map(|(mut server, until)| {
                rename(&mut server);
                (server, until)
            })
            .collect();
        if let Some(server) = self.dj_server.as_mut() {
            rename(server);
        }
        if let Some(target) = self.dj_target.as_mut() {
            rename(target);
        }
        // Left out before, `prefs()` wrote the old home back over the
        // file's own fix (`config::follow_rename`).
        if let Some(home) = self.dj_home.as_mut() {
            rename(home);
        }
        self.seeds.rename_server(old, new);
        let rekey = |key: &super::SeedKey| key.renamed(old, new).unwrap_or_else(|| key.clone());
        self.lane.picked = self.lane.picked.iter().map(rekey).collect();
        self.lane.last_started = self.lane.last_started.as_ref().map(rekey);
        // The blend's marks follow too (decision 39): a quick skip of the
        // renamed row is still the blend's, and the pass-over still names it.
        self.lane.blended = self.lane.blended.as_ref().map(rekey);
        let passed: Vec<super::SeedKey> = self.lane.passed_over.iter().map(rekey).collect();
        self.lane.passed_over.clear();
        for key in passed {
            if !self.lane.passed_over.contains(&key) {
                self.lane.passed_over.push(key);
            }
        }
        // The shapes in hand too. One still out answers under the old name,
        // so it is let go, and what plays and what comes next are asked for
        // anew ([`App::prefetch_waveform`]).
        self.waveforms = std::mem::take(&mut self.waveforms)
            .into_iter()
            .filter(|(_, bars)| bars.is_some())
            .map(|(song, bars)| (rekey(&song), bars))
            .collect();
        self.waveform_order =
            self.waveform_order.iter().map(rekey).filter(|song| self.waveforms.contains_key(song)).collect();
    }

    /// The peer a sign-in at `identity` is for: the session's own, when
    /// the identity is that peer's parent. A peer has no accounts of its
    /// own — the parent's token went stale, the parent takes the sign-in —
    /// and the session that follows must go on browsing the peer
    /// (multi-server contract, clause 26), not the parent's library.
    pub(crate) fn peer_behind(&self, identity: &str) -> Option<i64> {
        self.session
            .peer
            .as_ref()
            .filter(|(parent, _)| crate::config::same_server(parent, identity))
            .map(|(_, id)| *id)
    }

    /// Where a sign-in with an account of the server `account` goes now, and
    /// the loopback token that opens that way: the address the server goes
    /// by, or the bridge of its tunnel. None while the tunnel is not up. To
    /// be asked as the sign-in is sent: the port a tunnel had when its server
    /// asked can be another server's a moment later, and the password would
    /// be that one's to read.
    pub(crate) fn sign_in_address(&self, account: &str) -> Option<(String, Option<String>)> {
        if !crate::quickconnect::is_tunnel_id(account) {
            return Some((account.to_string(), None));
        }
        match self.tunnels.get(account) {
            Some(super::TunnelState::Up { local_url, local_token, .. }) => {
                Some((local_url.clone(), Some(local_token.clone())))
            }
            _ => None,
        }
    }

    /// Point the session at another saved server and reconnect — the GUI's
    /// server switch. The same door as [`App::begin`], with the teardown a
    /// mid-session change needs first.
    ///
    /// What is playing keeps playing, and so does the rest of the queue:
    /// every row carries its own server and resolves against it at play
    /// time ([`App::play_index`]), so a switch changes what the browser
    /// shows and nothing else (contract clause 11).
    pub(crate) fn adopt_server(&mut self, session: Session, last_path: Option<String>) -> Vec<Effect> {
        self.connected = false;
        self.session = session;
        self.shed_server_state();
        self.path = last_path.unwrap_or_default();
        self.begin()
    }

    /// Drop everything that belonged to the server being left — the
    /// announced next, the search, the browse — and keep the queue: its rows
    /// carry their own servers (contract clause 11). What is already
    /// streaming keeps playing. Shared by [`App::adopt_server`] and the
    /// GUI's pairing-code dial, which can only shed once the new tunnel has
    /// actually answered.
    pub(crate) fn shed_server_state(&mut self) {
        // The Connected handler rebuilds capabilities, libraries and panes.
        // Every folder, library and search ask still out belongs to the old
        // server: the generation moves on, so their answers are dropped on
        // arrival, and their failures say nothing.
        self.session_gen = self.session_gen.wrapping_add(1);
        // The tunnel it may still be waiting for goes too: a server seated by
        // its answer alone, as a pasted code's is, never comes by `begin`.
        self.pending_tunnel = None;
        self.session_name = None;
        self.announced = None;
        self.search_hits = None;
        self.search_summary = None;
        self.query.clear();
        // Shut, too: left open, the keys of whatever the next server brings
        // up went into it unseen. So is a filter being typed over its rows.
        self.editing_query = false;
        self.filtering = false;
        // The box is empty, so no search is wanted: the marker that guards
        // stale results goes with it.
        self.search_submitted = None;
        self.search_out = false;
        self.search.set(Vec::new());
        self.search.trail.clear();
        self.search_stack = super::nav::Drill::new(super::SearchNode::Root);
        self.files.set(Vec::new());
        // The folder it was in too, the columns behind that, and the way back
        // from one being opened: the new server was asked for the old one's
        // folder, Back showed the old one's rows under the new one's name,
        // and the new one's failure put the old one's path back.
        self.path.clear();
        self.files.trail.clear();
        self.browse_undo = None;
        self.browse_undone = None;
        self.files.loading = true;
        // What the rooms waited for through a lapse was the old server's, and
        // so were the moves that failed.
        self.room_asks = RoomAsks::default();
        self.move_retry = None;
        // The album wall was the old server's too, and so were the
        // Artists and Genres lists.
        self.albums = None;
        self.artist_albums = None;
        self.albums_rev = self.albums_rev.wrapping_add(1);
        self.artists = None;
        self.genre_list = None;
        self.song_ranks = None;
        self.mood_undo = None;
        self.library.set(Vec::new());
        self.library.trail.clear();
        self.library_stack = super::nav::Drill::new(crate::tui::worker::LibraryNode::Root);
        // So were the songs similar to what plays: the new server may have
        // a song of its own under that path.
        self.now_discover = None;
        // The Discover room's answer, pins and prefs were the old server's
        // (discovery-page clause 31).
        self.reset_taste();
        // So were the Peer recs room's visit and its preview answers.
        self.reset_peer_recs();
        // And what was chosen for a sonic path: the songs are places in the
        // old one's index, and what it has yet to say of a path is no answer
        // of the next one's.
        self.reset_sonic_path();
        // Keep a copy's window and page marks were too; its state follows
        // the session's own server (keep-a-copy spec §3.2).
        self.keep_session_moved();
    }

    /// Every reply about who we are connected to, and how.
    ///
    /// One door, like the DJ panel's (audit #57), for the same reason:
    /// these all decide the same two flags -- connected and connecting.
    /// Reading them together is how you can see that they agree.
    pub(super) fn consume_session(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Connected { server, id, username, token, ping } => {
                let opens_at = self.opens_at.take();
                if self.overtaken(&id) {
                    return Vec::new();
                }
                // A Connected for a server this session was never seated on
                // — a pasted code's dial answering while another server is
                // up — is a fresh session: nothing of the old one's
                // identity, token, name or place may carry over, or the old
                // server's token rides every request to the new one (the
                // review's token leak). A reconnect to the same identity
                // keeps what it had. A peer is seated as the peer its
                // identity names: as a server of one's own it would lose
                // its tunnel, and its 401 would ask for a password.
                let last = self.last_server();
                let fresh = !last.is_empty() && !crate::config::same_server(&id, last);
                let plotted = self.capabilities.discovery_path;
                if fresh {
                    self.session.peer =
                        crate::config::peer_identity_parts(&id).map(|(row, parent)| (parent.to_string(), row));
                    self.session.server_id = id.clone();
                    self.session.token = None;
                    // It does not say who it was asked as: that is who is saved
                    // of it.
                    let owner = crate::config::account_of(&id);
                    let saved = self.servers.iter().find(|s| crate::config::same_server(&s.id, owner));
                    self.session.username = saved.and_then(|s| s.username.clone());
                    // A code leads to the server it names. The last one's was
                    // saved as this one's, whose own it took the place of, and
                    // whose sign-in then went where that code leads.
                    self.session.tunnel_code = self.session.tunnel_code.take().filter(|code| {
                        crate::quickconnect::parse_code(code).is_ok_and(|code| crate::config::same_server(&code.server_id(), owner))
                    });
                    // Whether a certificate no one vouches for is taken goes
                    // by who answered, too: the last one's yes was this one's,
                    // or its no. A tunnel has no certificate. One that is not
                    // saved was asked with what the session has, where the
                    // sign-in's form has put its box.
                    self.session.self_signed = !crate::quickconnect::is_tunnel_id(owner)
                        && saved.map_or(self.session.self_signed, |s| s.self_signed);
                    self.shed_server_state();
                }
                if let Some(path) = opens_at {
                    self.path = path;
                }
                let seat = ApiCmd::Seat { server: server.clone(), identity: id.clone(), token: token.clone() };
                self.seated_as = id.clone();
                self.moves_void = self.moves_out;
                self.unpaired.clear();
                self.connected = true;
                (self.connecting, self.signing_in) = (false, false);
                self.move_retry = None;
                self.session.server = server;
                self.session.server_id = id;
                self.note_the_seat();
                let just_signed_in = username.is_some() && token.is_some();
                let asked_no_account = username.is_none() && token.is_none();
                if token.is_some() {
                    self.session.token = token;
                }
                if username.is_some() && username != self.session.username {
                    // Another account on the same server can see other
                    // libraries: the Artists and Genres lists kept for the
                    // rooms were the last one's (performance audit #99). The
                    // album wall keeps its own lifecycle — dropped while it
                    // stands, it would wait on an ask nothing sent.
                    self.artists = None;
                    self.genre_list = None;
                    // So was what they had chosen for a sonic path.
                    self.reset_sonic_path();
                }
                if username.is_some() {
                    self.session.username = username;
                }
                // A code pasted while a peer is browsed, whose parent it leads
                // to and is saved under. Where that asks for no account the
                // token in hand is from before, and can be the peer's guest's:
                // the parent is saved with its own.
                let parent = self.session.peer.as_ref().map(|(parent, _)| parent);
                let known = parent.and_then(|parent| self.servers.iter().find(|s| crate::config::same_server(&s.id, parent)));
                let newly_paired = asked_no_account
                    && parent.is_some()
                    && self.session.tunnel_code.is_some()
                    && known.and_then(|known| known.pairing.as_ref()) != self.session.tunnel_code.as_ref();
                if newly_paired {
                    self.session.token = known.and_then(|known| known.token.clone());
                }
                self.capabilities = crate::api::types::Capabilities::from(ping.as_ref());
                // A peer keeps none of the optional features: its similar
                // tracks, sonic path and playlists are off the federation
                // allowlist, whatever the peer reports (contract clause 26).
                if self.session.peer.is_some() {
                    self.capabilities = crate::api::types::Capabilities::default();
                }
                // The Auto-DJ rows and the Sonic Path tab both turn on what
                // the ping just said; a reconnect can be a different server.
                // What was chosen for a path outlasts one to the same server,
                // but for one that plots none any more.
                self.dj_panel.rebuild(&self.dj, self.dj_info.as_ref(), self.dj_is_peer());
                if plotted && !self.capabilities.discovery_path {
                    self.reset_sonic_path();
                }
                // A tab this server cannot serve is off the strip, so being
                // left standing on one is being on a tab with no number.
                if !self.tab.available(self.capabilities) {
                    self.tab = Tab::Files;
                }
                // Other libraries than before: the columns on the way back are
                // what the last account saw, and one of them is the list of
                // its libraries. What is behind is asked for anew.
                if self.libraries != ping.vpaths {
                    self.libraries = ping.vpaths.clone();
                    self.files.trail.clear();
                    self.browse_undo = None;
                    self.browse_undone = None;
                }
                // Cover filenames only mean anything to the server that
                // minted them; a reconnect may be a different server. The
                // order goes with the map: a name left behind in it would
                // come back doubled once a late answer files it again. A
                // claim still unanswered is withdrawn as it goes, as an
                // eviction's is: no lane asks for it once the session has
                // moved on (the review of performance audit #88).
                let withdrawn: Vec<Effect> =
                    self.art.drain().filter_map(|(name, value)| super::withdrawal(name, value)).collect();
                self.art_order.clear();
                self.art_small.clear();
                self.path_came_up();
                // The playing track's cover went with them, and only a
                // track's start asked for the original: the queue panel and
                // the wall, asking first, left its big box on their small
                // copy for the rest of the track (the integration check of
                // performance audit #92).
                let playing_cover = self.fetch_art();
                let libraries = ping.vpaths.len() as u64;
                let key = format!("conn.connected_{}", super::plural_form(libraries));
                self.info(t!(key.as_str(), server = self.server_display(), count = libraries));

                // A DJ armed on this very server learns what it offers from
                // this ping until its probe answers (auto-dj contract, 19).
                let dj_effects = self.dj_session_connected();

                // Opening the browser again: whatever this browse comes back
                // with is where we are, since neither `~` nor a remembered
                // path is a promise about how the server will spell it.
                self.opening = true;
                let mut effects = vec![
                    // Ahead of all that is asked of it.
                    Effect::Api(seat),
                    self.ask_folder(self.opening_path()),
                    Effect::Audio(AudioCmd::SetVolume(self.volume)),
                    Effect::Audio(AudioCmd::SetCrossfade(self.crossfade)),
                    Effect::Audio(AudioCmd::SetGapless(self.gapless)),
                    Effect::Audio(AudioCmd::SetBlendSkips(self.blend_skips)),
                    Effect::Audio(AudioCmd::SetPauseFade(self.pause_fade)),
                ];
                effects.extend(withdrawn);
                effects.extend(playing_cover);
                effects.extend(dj_effects);
                // Worth persisting when we hold a token we logged in for — or
                // a pairing code, which is the only way back to this server
                // even when it needs no login at all. A peer session holds
                // the parent's, saved under the parent already unless a
                // sign-in was made on the way to it, or its code pasted.
                let signed_in = self.session.token.is_some() && self.session.username.is_some();
                let worth_saving = match self.session.peer {
                    Some(_) => just_signed_in || newly_paired,
                    None => signed_in || self.session.tunnel_code.is_some(),
                };
                if worth_saving {
                    effects.push(Effect::SaveSession);
                }
                // What asks the parent itself, Keep a copy and the peer's
                // ticket, does so from here on: with the new one, though the
                // save it is read back from is still to come.
                if just_signed_in
                    && let Some((parent, _)) = &self.session.peer
                    && let Some(known) = self.servers.iter_mut().find(|known| crate::config::same_server(&known.id, parent))
                {
                    known.token = self.session.token.clone();
                }
                // The peers this server lists, folded into the saved list
                // (contract clause 20); a server that stopped listing any
                // marks the ones it had missing.
                // Whether this server hands its devices direct access to
                // its peers (contract clause 27) — read here, with the
                // token, since the flag is caller-scoped.
                if self.session.peer.is_none() && !self.session.server_id.is_empty() {
                    if ping.federation_direct {
                        self.direct_offered.insert(self.session.server_id.clone());
                    } else {
                        self.direct_offered.remove(&self.session.server_id);
                    }
                }
                if self.session.peer.is_none() && !self.session.server_id.is_empty() {
                    let parent = self.session.server_id.clone();
                    if self.capabilities.federation_browse {
                        effects.push(Effect::Api(ApiCmd::FederationPeers { parent }));
                    } else {
                        effects.push(Effect::SavePeers { parent, listed: Vec::new() });
                    }
                }
                // A peer's own tunnel, or the ticket for it, came while the
                // session was on its way through the parent. Each moves a
                // session as it comes, and there was none to move. Behind the
                // first folder's ask, which waits for no move. One that dials
                // again takes it once it is connected ([`App::move_when_due`]).
                if self.own_way_serves() && !self.session_is_direct() {
                    let pid = self.session.server_id.clone();
                    effects.extend(self.retarget_to_direct(&pid));
                }
                effects
            }
            // What the network answered is the shell's to list (its servers
            // room reads the event itself).
            Event::ServersDiscovered(_) => Vec::new(),
            Event::NeedsLogin { server, id, token } => {
                // A peer's ticket, whoever is browsed by now.
                if let Some(token) = &token {
                    self.refuse_ticket(&id, token, true);
                }
                // The parent renews it, and its proxies take the session
                // meanwhile (contract clause 27).
                if self.guest_turned_away(&token) {
                    let what = self.server_name_of(&id);
                    self.info(t!("conn.renewing", server = what));
                    return self.begin();
                }
                // A sign-in sent without an account carries no token, whatever
                // the session has: this answers it.
                if token.is_none() && self.is_picked(&id) {
                    self.signing_in = false;
                }
                // A reply from a connection attempt that has been overtaken —
                // we already reached somewhere else, or are on the way there.
                // Applying it would drag the session back to a login form.
                if !self.wants_sign_in(&id, &token) {
                    return Vec::new();
                }
                self.connecting = false;
                // A tunnel that came up and was asked to sign in: the shell's
                // form holds the identity of the server whose account signs
                // in, and where that stands is looked up as it is sent
                // ([`App::sign_in_address`]).
                self.info(if self.tunnel_at(&server).is_some() {
                    t!("gui.srv.tunnel_signin")
                } else {
                    t!("gui.srv.sign_in")
                });
                Vec::new()
            }
            // Of a server left before it answered, or of an ask from before
            // the one that was: nobody waits for it.
            Event::ConnectFailed { id, .. } if self.connected || !self.is_picked(&id) => Vec::new(),
            Event::ConnectFailed { why, .. } => {
                (self.connecting, self.signing_in) = (false, false);
                self.clear_pending();
                self.undo_browse();
                self.put_back_moods();
                self.error(why);
                Vec::new()
            }
            Event::Unauthorized { token } => {
                // With no session up there is none to end: the 401 is the
                // last one's.
                if !self.connected {
                    return Vec::new();
                }
                if !self.signed_out_by(&token) {
                    // A direct peer's wall stopped honouring the guest token:
                    // renew it through the parent rather than asking anyone
                    // to sign in (contract clause 27).
                    return if token == self.session.token { self.guest_lapsed() } else { self.refused_behind() };
                }
                // An established session went bad: the shell offers its
                // sign-in for the server we were already using.
                self.connected = false;
                self.connecting = false;
                self.session.token = None;
                self.error(t!("conn.expired"));
                Vec::new()
            }
            // The caller matches exactly the events above.
            _ => Vec::new(),
        }
    }

    /// Every word from the worker about a tunnel: the registry the queue's
    /// rows resolve against (contract clause 38), and the session waiting on
    /// one to come up.
    pub(super) fn consume_tunnel(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::TunnelUp { id, local_url, local_token } => {
                // The system may hand a port let go to any tunnel after it.
                self.peer_bridges.retain(|_, url| !crate::config::same_server(url, &local_url));
                if id.starts_with(crate::config::PEER_ID_PREFIX) {
                    self.peer_bridges.insert(id.clone(), local_url.clone());
                }
                self.tunnels.insert(
                    id.clone(),
                    super::TunnelState::Up {
                        local_url,
                        local_token,
                        status: crate::quickconnect::TunnelStatus::Connected,
                        path: None,
                    },
                );
                self.tunnel_retry.remove(&id);
                if let Some(state) = self.direct.get_mut(&id) {
                    state.taken = true;
                }
                self.path_came_up();
                let mut effects = Vec::new();
                if self.pending_tunnel.as_deref() == Some(id.as_str()) {
                    self.pending_tunnel = None;
                    effects.extend(self.connect_over_tunnel(&id));
                } else if self.session.server.is_empty()
                    && crate::config::same_server(&id, self.session_transport())
                    && let Some((at, _)) = self.sign_in_address(&id)
                {
                    // Up at a later dial than the one its Connect waited for.
                    // The browser stays offline until the user tries again,
                    // but this is where the server's songs are, and where all
                    // that is asked for one of them goes.
                    self.session.server = at;
                }
                // The row parked on it starts — at its restored spot when it
                // holds one (contract clause 37).
                if let Some(wait) = self.tunnel_wait.as_ref().filter(|w| w.id == id) {
                    let index = wait.index;
                    self.tunnel_wait = None;
                    effects.extend(self.play_row_resuming(index));
                }
                // A DJ armed on this tunnel probes and asks for an owed
                // turn (auto-dj contract, clause 35).
                effects.extend(self.dj_tunnel_up(&id));
                // The browsed peer's own tunnel: the session moves onto it,
                // browse stack and all (contract clause 27).
                if self.connected
                    && self.session.peer.is_some()
                    && crate::config::same_server(&id, &self.session.server_id)
                    && !self.session_is_direct()
                    && let Some(effect) = self.retarget_to_direct(&id)
                {
                    effects.push(effect);
                }
                effects
            }
            Event::TunnelFailed { id, rejected, why } => {
                // A failed swap on a tunnel that is up leaves it up.
                if !matches!(self.tunnels.get(&id), Some(super::TunnelState::Up { .. })) {
                    self.tunnels.insert(id.clone(), super::TunnelState::Down { rejected, why: why.clone() });
                    // One more rung on the ladder (contract clause 38).
                    let now = crate::clock::Instant::now();
                    let retry = self
                        .tunnel_retry
                        .entry(id.clone())
                        .or_insert(super::TunnelRetry { failed_at: now, failures: 0 });
                    retry.failures += 1;
                    retry.failed_at = now;
                }
                if self.pending_tunnel.as_deref() == Some(id.as_str()) {
                    self.pending_tunnel = None;
                    self.connecting = false;
                    self.clear_pending();
                    self.error(why.clone());
                }
                // A peer refusing its guest ticket is not a re-pair: the
                // parent re-mints it, and the reconcile asks at once
                // (contract clause 27). The proxy serves meanwhile.
                let peer = id.starts_with(crate::config::PEER_ID_PREFIX);
                if rejected
                    && peer
                    && let Some(state) = self.direct.get_mut(&id)
                {
                    state.refused = state.ticket.as_ref().map(|t| t.ticket.clone());
                    state.last_ask = None;
                }
                // A row parked on a tunnel the server refused walks on like a
                // row the engine refused; one whose server did not answer
                // keeps waiting for the ladder.
                if rejected
                    && !peer
                    && let Some(wait) = self.tunnel_wait.as_ref().filter(|w| w.id == id)
                {
                    let index = wait.index;
                    self.tunnel_wait = None;
                    return self.unplayable(index, why);
                }
                Vec::new()
            }
            Event::TunnelClosed { id } => {
                let left_behind = self.left_behind_by(&id);
                self.tunnels.remove(&id);
                if self.pending_tunnel.as_deref() == Some(id.as_str()) {
                    self.pending_tunnel = None;
                    self.connecting = false;
                    self.clear_pending();
                }
                // The browsed peer's own tunnel went: back through the
                // parent's proxies, browse stack and all.
                if left_behind {
                    return self.retarget_to_proxy().into_iter().collect();
                }
                Vec::new()
            }
            Event::TunnelStatus { id, status } => {
                if let Some(super::TunnelState::Up { status: current, .. }) = self.tunnels.get_mut(&id) {
                    *current = status;
                }
                // A running peer tunnel whose supervisor gave up on the guest
                // token: the parent re-mints it, and the swap re-dials at
                // once (contract clause 27). One refused before the tunnel
                // was ever connected with it waits out the gap: a peer that
                // takes none of them would have its parent mint without end.
                // A Quick Connect server's rotated code is a re-pair, not a
                // retry.
                if id.starts_with(crate::config::PEER_ID_PREFIX)
                    && let Some(state) = self.direct.get_mut(&id)
                {
                    if status == crate::quickconnect::TunnelStatus::Connected {
                        state.taken = true;
                    }
                    if status == crate::quickconnect::TunnelStatus::Rejected && state.refused.is_none() {
                        state.refused = state.ticket.as_ref().map(|t| t.ticket.clone());
                        if state.taken {
                            state.last_ask = None;
                        }
                    }
                }
                Vec::new()
            }
            Event::TunnelPath { id, path } => {
                if let Some(super::TunnelState::Up { path: current, .. }) = self.tunnels.get_mut(&id) {
                    *current = Some(path);
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// The parent's answer about direct access to one of its peers
    /// (contract clause 27): a ticket dials the peer's own tunnel — or swaps
    /// into the running one and moves a browsed peer's session onto it; a
    /// refusal holds for the session and puts the peer back on the proxy;
    /// a failure waits for the gap.
    pub(super) fn consume_direct(
        &mut self,
        parent: &str,
        id: i64,
        answer: crate::api::types::DirectAnswer,
    ) -> Vec<Effect> {
        use crate::api::types::DirectAnswer;
        let pid = crate::config::peer_identity(parent, id);
        let now = crate::clock::Instant::now();
        let browsed = self.session.peer.is_some()
            && crate::config::same_server(&pid, &self.session.server_id);
        let mut effects = Vec::new();
        match answer {
            DirectAnswer::Granted(ticket) => {
                let state = self.direct.entry(pid.clone()).or_default();
                state.asking = false;
                state.denied = false;
                state.last_failure = None;
                let changed = state.ticket.as_ref().map(|t| t.ticket.as_str()) != Some(ticket.ticket.as_str());
                if !changed {
                    // The same ticket again — the parent's cache was not due
                    // for a re-mint. A refused one stays refused, and the gap
                    // applies before the next ask: the next tick ends the
                    // rooms' wait for a new one, or asks for it, where this
                    // was asked for before the refusal.
                    if state.refused.is_some() {
                        state.last_failure = Some(now);
                    }
                    return effects;
                }
                state.ticket = Some(ticket.clone());
                state.fetched_at = Some(now);
                state.refused = None;
                state.taken = false;
                match self.tunnels.get(&pid) {
                    // In place: same port, the queued URLs survive; only what
                    // is asked for from now on carries the new token.
                    Some(super::TunnelState::Up { .. }) => {
                        effects.push(Effect::Api(ApiCmd::TunnelCredential {
                            id: pid.clone(),
                            credential: ticket.ticket.as_str().into(),
                        }));
                        // Read by the parent meanwhile, the session goes over
                        // once the tunnel is connected (`move_when_due`).
                        if browsed
                            && self.connected
                            && (self.session_is_direct() || self.own_way_serves())
                            && let Some(effect) = self.retarget_to_direct(&pid)
                        {
                            effects.push(effect);
                        }
                        // A row held for the renewal plays again.
                        if let Some(wait) = self.tunnel_wait.as_ref().filter(|w| w.id == pid) {
                            let index = wait.index;
                            self.tunnel_wait = None;
                            effects.extend(self.play_row_resuming(index));
                        }
                    }
                    // A refused dial left it down: the reconcile dials again
                    // with the new ticket.
                    Some(super::TunnelState::Down { .. }) => {
                        self.tunnels.remove(&pid);
                    }
                    _ => {}
                }
            }
            DirectAnswer::Denied(_reason) => {
                let state = self.direct.entry(pid.clone()).or_default();
                state.asking = false;
                state.denied = true;
                state.ticket = None;
                state.refused = None;
                let left_behind = self.left_behind_by(&pid);
                if self.tunnels.remove(&pid).is_some() {
                    self.tunnel_retry.remove(&pid);
                    effects.push(Effect::Api(ApiCmd::TunnelClose { id: pid.clone() }));
                }
                if left_behind
                    && let Some(effect) = self.retarget_to_proxy()
                {
                    effects.push(effect);
                }
                // A row held for the renewal plays through the proxy now.
                if let Some(wait) = self.tunnel_wait.as_ref().filter(|w| w.id == pid) {
                    let index = wait.index;
                    self.tunnel_wait = None;
                    effects.extend(self.play_row_resuming(index));
                }
            }
            DirectAnswer::Failed(_) | DirectAnswer::SignedOut => {
                let what = self.server_name_of(&pid);
                // What a row that waited gives for its reason, and what the
                // rooms say. A 401's own words are the command line's.
                let (why, says) = match answer {
                    DirectAnswer::Failed(why) => (why.clone(), format!("{what}: {why}")),
                    _ => {
                        let says = t!("conn.not_renewed", server = what).to_string();
                        (says.clone(), says)
                    }
                };
                let state = self.direct.entry(pid.clone()).or_default();
                state.asking = false;
                state.last_failure = Some(now);
                // The rooms that waited are told why, where nothing else out
                // may renew it, and this was asked for since the refusal.
                let answered = state.last_ask.is_some();
                if browsed && answered && !self.renewal_coming() {
                    self.end_lapsed_waits(&says);
                }
                if let Some(wait) = self.tunnel_wait.as_ref().filter(|w| w.id == pid) {
                    let index = wait.index;
                    self.tunnel_wait = None;
                    return self.unplayable(index, why);
                }
            }
        }
        effects
    }
}
