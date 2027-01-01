//! Client for the mStream v1 JSON API.
//!
//! Sync on the outside, async underneath on the shared runtime — the TUI will
//! call these from a worker thread. Auth is the raw JWT in an `x-access-token`
//! header (never `Bearer`, and never in the query string for API calls, so it
//! stays out of server logs); only *stream* URLs carry `?token=`, which is what
//! lets them be handed straight to the playback engine.
//!
//! Servers with no users configured run in "public mode" and authenticate every
//! request, so a token-less client is valid and supported.

pub mod server_url;
/// The SD-card transfer's routes and its downloads to a file. Native only,
/// as the `device` module that drives it is (src/main.rs).
#[cfg(not(target_arch = "wasm32"))]
pub mod transfer;
pub mod types;
pub mod urls;
// Add from YouTube's routes, with an error that keeps what its copy needs.
pub mod ytdl;
// The Peer recs room's one door: its commands, its events and the shaper
// both workers share (peer-recs contract §1.4).
pub(crate) mod peer_recs_door;

use std::fmt;
#[cfg(not(target_arch = "wasm32"))]
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use reqwest::{Method, StatusCode, Url};
use serde::de::DeserializeOwned;

#[cfg(not(target_arch = "wasm32"))]
use crate::runtime;
use types::*;
use urls::TranscodeCodec;

#[cfg(not(target_arch = "wasm32"))]
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(not(target_arch = "wasm32"))]
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// The ceiling for the one endpoint that can make the server work before it
/// can answer.
///
/// [`Client::waveform_async`] documents a first call as taking as long as
/// ffmpeg takes to decode the track — up to 30 seconds. Under the shared
/// [`REQUEST_TIMEOUT`] that is not a slow success, it is a guaranteed
/// failure: the exact case the endpoint exists to serve could never come
/// back, and the caller cached the timeout as "this track has no shape".
#[cfg(not(target_arch = "wasm32"))]
const DECODE_TIMEOUT: Duration = Duration::from_secs(45);

/// The ceiling for a call that waits on a torrent daemon's round trip; the
/// browser build has no per-request timeout to set.
#[cfg(not(target_arch = "wasm32"))]
fn daemon_ceiling() -> Option<std::time::Duration> {
    Some(DECODE_TIMEOUT)
}
#[cfg(target_arch = "wasm32")]
fn daemon_ceiling() -> Option<std::time::Duration> {
    None
}
/// A discovery snapshot download: the server answers once the transfer is
/// verified, and a cross-network pull can take minutes (its own ceiling
/// is ten). The server's logs download shares it: the zip is built while
/// it streams, and a server that writes large log files sends minutes of
/// it over a slow link.
#[cfg(not(target_arch = "wasm32"))]
const FETCH_TIMEOUT: Duration = Duration::from_secs(600);

/// The logs download's ceiling, [`FETCH_TIMEOUT`]; the browser build has
/// no per-request timeout to set.
#[cfg(not(target_arch = "wasm32"))]
fn download_ceiling() -> Option<std::time::Duration> {
    Some(FETCH_TIMEOUT)
}
#[cfg(target_arch = "wasm32")]
fn download_ceiling() -> Option<std::time::Duration> {
    None
}

/// The torrent routes' ceiling: a seed check hashes the torrent's files
/// on the server's disk and auto-detect may reach for tags, both slower
/// than any listing. The record waits 45 seconds too.
/// Spelled out rather than gated: the browser build passes it through
/// [`Client::post_multipart`], which drops it there (the fetch backend
/// owns its own ceiling).
const DETECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);

/// The directory to ask [`Client::file_explorer`] for when what you want is
/// "wherever it makes sense to start".
///
/// The server resolves it: one library and you land inside it, several and
/// you get the list to choose from. Asking for `""` always gives the list —
/// which on the common single-library setup is one row that everyone has to
/// step through before reaching any music.
pub const BEST_START: &str = "~";

#[derive(Debug)]
pub enum ApiError {
    /// Could not reach the server at all.
    Network(String),
    /// 401 — no token, expired token, or bad credentials.
    Unauthorized,
    /// 403 — authenticated but not allowed. mStream also uses this for
    /// "feature disabled" and for request-validation failures, so it must not
    /// be confused with [`ApiError::Unauthorized`]: it never means "log in
    /// again".
    Forbidden(String),
    NotFound(String),
    /// Any other non-2xx, with the server's `error` message when it sent one.
    Server { status: u16, message: String },
    /// 2xx whose body wasn't the shape we expected.
    Decode { endpoint: String, message: String },
    Config(String),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Network(e) => write!(f, "could not reach server: {e}"),
            ApiError::Unauthorized => {
                write!(f, "not authorized — run `mstream-player login` (or the token expired)")
            }
            ApiError::Forbidden(what) => write!(f, "not permitted: {what}"),
            ApiError::NotFound(what) => write!(f, "not found: {what}"),
            ApiError::Server { status, message } => write!(f, "server error {status}: {message}"),
            ApiError::Decode { endpoint, message } => {
                write!(f, "unexpected response from {endpoint}: {message}")
            }
            ApiError::Config(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ApiError {}

/// Why a discovery plug-in call has no answer, as the Discover room words
/// it (discovery-page clause 130): the server's own words for a refusal —
/// never a bare code — apart from a server that did not answer. A 401 is
/// not here: it is the session's problem, the same as for any read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginFailure {
    /// The server answered no (400, 403, 404, 409, 429, …), in its words —
    /// "Uploading Disabled", "your queue is full".
    Refused { status: u16, words: String },
    /// The server could not be reached: "your server didn't answer".
    Unreachable(String),
    /// It answered, but not in a shape this client reads.
    Failed(String),
    /// A start's 409 `destination_changed` (discovery-page clause 146): the
    /// place the client showed is no longer where files land and nothing
    /// started — with the one in force now as a pin reads: `Some(None)`
    /// nowhere, `None` an answer that named none this client reads.
    DestinationChanged(Option<Option<CollectionDestination>>),
}

impl PluginFailure {
    pub fn of(error: &ApiError) -> PluginFailure {
        match error {
            ApiError::Forbidden(words) => PluginFailure::Refused { status: 403, words: words.clone() },
            ApiError::NotFound(words) => PluginFailure::Refused { status: 404, words: words.clone() },
            ApiError::Server { status, message } => PluginFailure::Refused { status: *status, words: message.clone() },
            ApiError::Network(e) => PluginFailure::Unreachable(e.clone()),
            other => PluginFailure::Failed(other.to_string()),
        }
    }

    /// The words to show after "<what failed>: " — a changed destination
    /// carries the server's code alone: the room words it.
    pub fn words(&self) -> &str {
        match self {
            PluginFailure::Refused { words, .. } => words,
            PluginFailure::Unreachable(e) | PluginFailure::Failed(e) => e,
            PluginFailure::DestinationChanged(_) => "destination_changed",
        }
    }

    /// The server did not answer at all.
    pub fn unreachable(&self) -> bool {
        matches!(self, PluginFailure::Unreachable(_))
    }
}

/// The discovery catalog's one-argument peer actions — each is
/// `POST api/v1/admin/discovery/p2p/<route> {endpointId}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerAction {
    /// Drop the held snapshot (the catalog row stays).
    RemoveSnapshot,
    /// Drop an offline server from the catalog now; it returns on its
    /// next announcement. Refused (409) while its snapshot is held.
    Forget,
    /// Blocklist + snapshot + catalog row, all in one server-side action.
    Block,
    Unblock,
}

impl PeerAction {
    fn path(self) -> &'static str {
        match self {
            PeerAction::RemoveSnapshot => "api/v1/admin/discovery/p2p/peer-dbs/remove",
            PeerAction::Forget => "api/v1/admin/discovery/p2p/forget",
            PeerAction::Block => "api/v1/admin/discovery/p2p/block",
            PeerAction::Unblock => "api/v1/admin/discovery/p2p/unblock",
        }
    }
}

/// A federation key's expiry, as the limits route takes it: leave it as it
/// is, clear it, or set a new future cutoff (which is also how an expired
/// key is renewed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpiryChange {
    Keep,
    Never,
    /// ISO 8601, in the future.
    At(String),
}

/// A backup destination to add: `POST api/v1/admin/backup/destinations`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBackupDestination {
    pub library_id: i64,
    pub dest_path: String,
    /// `after-scan` | `daily` | `manual`.
    pub trigger_type: String,
    /// Required with `daily`.
    pub daily_at_hour: Option<u32>,
    pub retention_days: u32,
    pub inter_file_delay_ms: u32,
    /// None = the server's defaults, and whatever they become later.
    pub exclude_globs: Option<Vec<String>>,
}

/// The credentials a torrent probe sends: the fields a client lacks
/// (qBittorrent has no RPC path, Deluge no username) stay `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TorrentCreds {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: String,
    pub rpc_path: Option<String>,
    pub use_https: bool,
}

impl TorrentCreds {
    fn body(&self) -> serde_json::Value {
        let mut body = serde_json::json!({
            "host": self.host,
            "port": self.port,
            "password": self.password,
            "useHttps": self.use_https,
        });
        if let Some(u) = &self.username {
            body["username"] = serde_json::json!(u);
        }
        if let Some(p) = &self.rpc_path {
            body["rpcPath"] = serde_json::json!(p);
        }
        body
    }
}

/// What `PUT /admin/users` takes: the account and its first grants. The
/// server has no `allowFileModify` here — that flag starts on and is set
/// afterwards through [`UserAccess`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewUser {
    pub username: String,
    pub password: String,
    pub vpaths: Vec<String>,
    pub admin: bool,
    pub allow_mkdir: bool,
    pub allow_upload: bool,
    pub allow_server_audio: bool,
}

impl NewUser {
    fn body(&self) -> serde_json::Value {
        serde_json::json!({
            "username": self.username,
            "password": self.password,
            "vpaths": self.vpaths,
            "admin": self.admin,
            "allowMkdir": self.allow_mkdir,
            "allowUpload": self.allow_upload,
            "allowServerAudio": self.allow_server_audio,
        })
    }
}

/// The five flags `POST /admin/users/access` sets as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserAccess {
    pub admin: bool,
    pub allow_mkdir: bool,
    pub allow_upload: bool,
    pub allow_file_modify: bool,
    pub allow_server_audio: bool,
}

impl UserAccess {
    /// A user's flags as the server holds them — the base every toggle
    /// echoes.
    pub fn of(user: &AdminUser) -> Self {
        UserAccess {
            admin: user.admin,
            allow_mkdir: user.allow_mkdir,
            allow_upload: user.allow_upload,
            allow_file_modify: user.allow_file_modify,
            allow_server_audio: user.allow_server_audio,
        }
    }

    fn body(&self, username: &str) -> serde_json::Value {
        serde_json::json!({
            "username": username,
            "admin": self.admin,
            "allowMkdir": self.allow_mkdir,
            "allowUpload": self.allow_upload,
            "allowFileModify": self.allow_file_modify,
            "allowServerAudio": self.allow_server_audio,
        })
    }
}

/// The fields a `PATCH` may carry; None leaves a field alone.
/// `exclude_globs`: None = untouched, Some(None) = back to the server's
/// defaults, Some(Some(list)) = pinned to that list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackupPatch {
    pub dest_path: Option<String>,
    pub trigger_type: Option<String>,
    pub daily_at_hour: Option<Option<u32>>,
    pub retention_days: Option<u32>,
    pub inter_file_delay_ms: Option<u32>,
    pub enabled: Option<bool>,
    pub exclude_globs: Option<Option<Vec<String>>>,
}

impl BackupPatch {
    fn body(&self) -> serde_json::Value {
        let mut body = serde_json::Map::new();
        if let Some(v) = &self.dest_path {
            body.insert("destPath".into(), serde_json::json!(v));
        }
        if let Some(v) = &self.trigger_type {
            body.insert("triggerType".into(), serde_json::json!(v));
        }
        if let Some(v) = &self.daily_at_hour {
            body.insert("dailyAtHour".into(), serde_json::json!(v));
        }
        if let Some(v) = self.retention_days {
            body.insert("retentionDays".into(), serde_json::json!(v));
        }
        if let Some(v) = self.inter_file_delay_ms {
            body.insert("interFileDelayMs".into(), serde_json::json!(v));
        }
        if let Some(v) = self.enabled {
            body.insert("enabled".into(), serde_json::json!(v));
        }
        if let Some(v) = &self.exclude_globs {
            body.insert("excludeGlobs".into(), serde_json::json!(v));
        }
        serde_json::Value::Object(body)
    }
}

/// The discovery network's numeric settings, each its own route and body
/// key. Every one applies from the server's next check, no restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoverySetting {
    /// Disk the downloaded peer snapshots may use, total (10–100000 MB).
    MaxStorageMb,
    /// Days of silence before an offline server leaves the list (0 = never).
    PeerRetentionDays,
    /// How many servers' snapshots to keep downloaded automatically (0–50).
    AutoFetchCount,
    /// Days before a downloaded snapshot may be swapped out (0 = never).
    RotationDays,
    /// The sidecar memory watchdog's ceiling in MB (0 = off).
    SidecarMaxRssMb,
}

impl DiscoverySetting {
    /// The route and the body key it reads.
    fn route(self) -> (&'static str, &'static str) {
        match self {
            DiscoverySetting::MaxStorageMb => {
                ("api/v1/admin/discovery/p2p/max-storage", "maxPeerDbStorageMb")
            }
            DiscoverySetting::PeerRetentionDays => {
                ("api/v1/admin/discovery/p2p/peer-retention", "peerRetentionDays")
            }
            DiscoverySetting::AutoFetchCount => {
                ("api/v1/admin/discovery/p2p/auto-fetch-count", "autoFetchCount")
            }
            DiscoverySetting::RotationDays => ("api/v1/admin/discovery/p2p/rotation", "rotationDays"),
            DiscoverySetting::SidecarMaxRssMb => {
                ("api/v1/admin/discovery/p2p/sidecar-max-rss", "sidecarMaxRssMb")
            }
        }
    }

    /// The server's own bounds for the value (mirrors its Joi schema).
    pub fn bounds(self) -> (u64, u64) {
        match self {
            DiscoverySetting::MaxStorageMb => (10, 100_000),
            DiscoverySetting::PeerRetentionDays | DiscoverySetting::RotationDays => (0, 3650),
            DiscoverySetting::AutoFetchCount => (0, 50),
            DiscoverySetting::SidecarMaxRssMb => (0, 100_000),
        }
    }
}

/// Minimal percent-encoding for a query-string value: everything that is
/// not an unreserved character becomes %XX. Enough for tz names, cursors
/// and event ids.
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Run the async core to completion for the sync (native) surface.
///
/// The client is async at its core — one implementation serving both the
/// browser build (awaited on the JS event loop) and this wrapper, which
/// parks the caller's worker thread on the shared runtime. Kept `pub(crate)`
/// so worker code can drive the shared async helpers the same way.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn wait<T>(fut: impl Future<Output = Result<T, ApiError>>) -> Result<T, ApiError> {
    runtime::block_on(fut).map_err(ApiError::Network)?
}

pub struct Client {
    http: reqwest::Client,
    /// Always ends in `/` so `Url::join` appends instead of replacing the last
    /// segment — required for servers hosted under a reverse-proxy subpath.
    base: Url,
    token: Option<String>,
    /// Aimed at a federated peer: every API path is rewritten onto the
    /// parent's browse proxy, art onto its art proxy (contract clause 27).
    /// `base` and `token` are then the parent's.
    peer: Option<i64>,
    /// A federated peer's client however the peer is reached: its covers
    /// ask the peer's `l` rendition ([`urls::PEER_ART_COMPRESS`]). Implied
    /// by `peer`; set on its own for a peer over its own tunnel, whose
    /// `/album-art` is asked directly.
    compressed_art: bool,
    /// Aimed at a tunnel's loopback bridge: the token every request must
    /// carry as `__lt=…`, or the shared tunnel client drops the connection.
    local_token: Option<String>,
    /// Set once this server has shown it can't answer a listing that asks for
    /// metadata, so the fallback costs one wasted request per session rather
    /// than one per folder.
    plain_listings: AtomicBool,
    /// Set once this server has said it has no ffmpeg. Waveforms are the one
    /// optional feature the ping does *not* advertise, so the house rule —
    /// no flag, no probe — has nothing to read. This is the next best thing:
    /// probe once, believe the answer, and stop asking for the session.
    no_waveforms: AtomicBool,
    /// Where the card transfer's calls add every body byte they read: a
    /// federated peer's daily quota counts JSON, art and probes as well as
    /// files. `None` counts nothing. Set by [`transfer`]'s `with_meter`.
    #[cfg_attr(not(test), allow(dead_code))]
    meter: Option<Arc<AtomicU64>>,
    /// The card transfer's requests say `X-mStream-Purpose: copy`, which a
    /// peer whose key forbids copies refuses (mStream's
    /// `federation-limits.js`). Only a peer reached directly sees it: the
    /// parent's stream proxy does not forward the header.
    #[cfg_attr(not(test), allow(dead_code))]
    copying: bool,
}

impl Client {
    pub fn new(server: &str) -> Result<Self, ApiError> {
        Self::new_with(server, false)
    }

    /// [`Client::new`], with the per-server trust knob: `self_signed` skips
    /// TLS verification, for a server presenting its own certificate. Only
    /// callers holding that server's saved entry pass true — the flag lives
    /// on [`crate::config::ServerEntry`], never process-wide.
    pub fn new_with(server: &str, self_signed: bool) -> Result<Self, ApiError> {
        let mut base = Url::parse(server)
            .map_err(|e| ApiError::Config(format!("invalid server URL '{server}': {e}")))?;
        if !matches!(base.scheme(), "http" | "https") {
            return Err(ApiError::Config(format!(
                "server URL must be http or https, got '{}'",
                base.scheme()
            )));
        }
        if !base.path().ends_with('/') {
            let path = format!("{}/", base.path());
            base.set_path(&path);
        }

        #[cfg(not(target_arch = "wasm32"))]
        runtime::install_tls_provider();
        #[cfg(not(target_arch = "wasm32"))]
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .danger_accept_invalid_certs(self_signed)
            .build()
            .map_err(|e| ApiError::Config(format!("could not build http client: {e}")))?;
        // The fetch backend has no connect timeout to set; the browser owns
        // the socket and applies its own — TLS trust included, so the flag
        // cannot mean anything there.
        #[cfg(target_arch = "wasm32")]
        let http = {
            let _ = self_signed;
            reqwest::Client::new()
        };

        Ok(Client {
            http,
            base,
            token: None,
            peer: None,
            compressed_art: false,
            local_token: None,
            plain_listings: AtomicBool::new(false),
            no_waveforms: AtomicBool::new(false),
            meter: None,
            copying: false,
        })
    }

    pub fn with_token(mut self, token: Option<String>) -> Self {
        self.token = token;
        self
    }

    /// Aim this client at the parent's federated peer `id`: reads go
    /// through `/api/v1/federation/peers/{id}/api/…`, art through
    /// `…/art/…`. `None` is the parent itself.
    pub fn with_peer(mut self, peer: Option<i64>) -> Self {
        self.peer = peer;
        self
    }

    pub fn peer(&self) -> Option<i64> {
        self.peer
    }

    /// Mark this client as a federated peer's even when it is not aimed
    /// through the parent — a peer over its own tunnel — so its covers ask
    /// the same compressed rendition the parent's art proxy is asked for.
    pub fn with_compressed_art(mut self, on: bool) -> Self {
        self.compressed_art = on;
        self
    }

    /// Every request to a tunnel bridge carries its loopback token as
    /// `__lt=…`; `None` for a server reached directly.
    pub fn with_local_token(mut self, token: Option<String>) -> Self {
        self.local_token = token;
        self
    }

    /// Build a client from explicit overrides, falling back to the most
    /// recently used server. A stored token is looked up by server, so one is
    /// never sent to a host that didn't issue it.
    ///
    /// The config file is read only where an answer is actually missing.
    /// Loading it up front made a broken config defeat `--server` and
    /// `--token` together — the two flags whose whole job is to be the way
    /// round a config you cannot load (finding #42).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn resolve(server: Option<&str>, token: Option<&str>) -> Result<Self, ApiError> {
        let server = match server {
            // Whatever a `--server` flag carries gets the same treatment as
            // something typed into the connect screen.
            Some(server) => server_url::normalize(server).map_err(ApiError::Config)?,
            None => Self::remembered_server()?,
        };

        let client = Client::new(&server)?;
        let token = match token {
            Some(token) => Some(token.to_string()),
            None => {
                let credentials = crate::config::load_credentials().map_err(ApiError::Config)?;
                crate::config::token_for(&credentials, &server)
            }
        };
        Ok(client.with_token(token))
    }

    /// The server a bare command means: the most recently used one.
    #[cfg(not(target_arch = "wasm32"))]
    fn remembered_server() -> Result<String, ApiError> {
        let config = crate::config::load().map_err(ApiError::Config)?;
        match crate::config::preferred_server(&config) {
            // A tunnel server is remembered by identity, not address, and
            // reaching it means dialling its pairing code — which only the
            // player does. Say so rather than failing on a parse.
            Some(entry) if crate::quickconnect::is_tunnel_id(&entry.url) => Err(ApiError::Config(
                "the last server was reached with Quick Connect, which these commands \
                 cannot dial — pass --server <url>, or use the player"
                    .to_string(),
            )),
            // Its identity is no address either: it is reached through its
            // parent, with the parent's sign-in.
            Some(entry) if entry.peer.is_some() => Err(ApiError::Config(
                "the last server was a connected one, reached through the server that shares it, \
                 which these commands cannot do — pass --server <url>, or use the player"
                    .to_string(),
            )),
            Some(entry) => Ok(entry.url.clone()),
            None => Err(ApiError::Config(
                "no server given and none remembered — run \
                 `mstream-player login --server <url> --user <name>`"
                    .to_string(),
            )),
        }
    }

    /// Server base URL, without the trailing slash, for building stream URLs.
    pub fn server(&self) -> String {
        self.base.as_str().trim_end_matches('/').to_string()
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// True when the base URL would put credentials on the wire in the clear
    /// beyond the local network — callers should warn before sending them.
    pub fn is_insecure_remote(&self) -> bool {
        server_url::crosses_the_internet_unencrypted(self.base.as_str())
    }

    // ── Plumbing ────────────────────────────────────────────────────────────

    fn endpoint(&self, path: &str) -> Result<Url, ApiError> {
        let path = match self.peer {
            // The proxy takes the peer's own API path whole after `/api/`,
            // so `api/v1/db/albums` becomes `…/peers/3/api/api/v1/db/albums`.
            Some(peer) => match path.strip_prefix("album-art/") {
                Some(file) => format!("api/v1/federation/peers/{peer}/art/{file}"),
                None => format!("api/v1/federation/peers/{peer}/api/{path}"),
            },
            None => path.to_string(),
        };
        let mut url = self
            .base
            .join(&path)
            .map_err(|e| ApiError::Config(format!("could not build URL for {path}: {e}")))?;
        if let Some(token) = &self.local_token {
            url.query_pairs_mut().append_pair("__lt", token);
        }
        Ok(url)
    }

    async fn send<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<T, ApiError> {
        self.send_within(method, path, body, None).await
    }

    /// `send`, with a ceiling of this request's own instead of the client's.
    ///
    /// Only [`DECODE_TIMEOUT`] uses it. The browser build ignores the
    /// argument because the fetch backend has no per-request timeout to
    /// set — the browser owns that, as it does the connect timeout.
    async fn send_within<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
        longest: Option<std::time::Duration>,
    ) -> Result<T, ApiError> {
        self.send_request(method, path, body, longest, false).await
    }

    /// A discovery plug-in route: the user's OWN server always — never a
    /// peer's, through the parent's proxy or over the peer's own tunnel
    /// (discovery-page clause 100: a copy lands on the session's server,
    /// and a peer's plug-ins are not the user's) — with a 404's words kept.
    async fn send_plugin<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<T, ApiError> {
        self.own_server()?;
        self.send_request(method, path, body, None, true).await
    }

    /// The plug-in routes' guard: this client aims at the user's own
    /// server (discovery-page clause 100).
    fn own_server(&self) -> Result<(), ApiError> {
        if self.peer.is_some() || self.compressed_art {
            return Err(ApiError::Config("the plug-in routes are asked of your own server, not a connected one".into()));
        }
        Ok(())
    }

    async fn send_request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
        longest: Option<std::time::Duration>,
        words_on_404: bool,
    ) -> Result<T, ApiError> {
        let req = self.request(method, path, body, longest)?;
        self.finish_with(req, path, words_on_404).await
    }

    /// A request to `path` built as every read builds one: the endpoint,
    /// the request's own ceiling, the token, a JSON body.
    fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
        longest: Option<std::time::Duration>,
    ) -> Result<reqwest::RequestBuilder, ApiError> {
        let url = self.endpoint(path)?;
        #[allow(unused_mut)]
        let mut req = self.http.request(method, url);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(longest) = longest {
            req = req.timeout(longest);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = longest;
        if let Some(token) = &self.token {
            req = req.header("x-access-token", token);
        }
        if let Some(body) = &body {
            req = req.header("Content-Type", "application/json").body(
                serde_json::to_string(body)
                    .map_err(|e| ApiError::Config(format!("could not encode request: {e}")))?,
            );
        }
        Ok(req)
    }

    /// A GET whose body stays bytes: [`Client::send_within`]'s URL, header
    /// and ceiling, and [`Client::finish`]'s status mapping, read from the
    /// body as lossy text only when it is a refusal. The browser build
    /// ignores `longest`, as `send_within` does.
    async fn get_bytes(
        &self,
        path: &str,
        longest: Option<std::time::Duration>,
    ) -> Result<Vec<u8>, ApiError> {
        let url = self.endpoint(path)?;
        #[allow(unused_mut)]
        let mut req = self.http.get(url);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(longest) = longest {
            req = req.timeout(longest);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = longest;
        if let Some(token) = &self.token {
            req = req.header("x-access-token", token);
        }

        let resp = req.send().await.map_err(unreached)?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(unreached)?;
        let refusal = || extract_error(&String::from_utf8_lossy(&bytes));
        match status {
            StatusCode::UNAUTHORIZED => Err(ApiError::Unauthorized),
            StatusCode::FORBIDDEN => Err(ApiError::Forbidden(refusal())),
            StatusCode::NOT_FOUND => Err(ApiError::NotFound(path.to_string())),
            s if !s.is_success() => Err(ApiError::Server { status: s.as_u16(), message: refusal() }),
            _ => Ok(bytes.to_vec()),
        }
    }

    /// Send a built request and map the answer: only 401 is a session
    /// problem, the other failures carry the server's words as
    /// [`extract_error`] reads them out of the body.
    async fn finish<T: DeserializeOwned>(
        &self,
        req: reqwest::RequestBuilder,
        path: &str,
    ) -> Result<T, ApiError> {
        self.finish_with(req, path, false).await
    }

    /// [`Client::finish`], where a 404 may carry the server's words: the
    /// plug-in routes answer 404 for an unknown or switched-off plug-in or
    /// job, and those words are shown as they are (discovery-page clause
    /// 130) — `ApiError::NotFound` then carries them instead of the path.
    async fn finish_with<T: DeserializeOwned>(
        &self,
        req: reqwest::RequestBuilder,
        path: &str,
        words_on_404: bool,
    ) -> Result<T, ApiError> {
        let (status, text) = read_answer(req).await?;
        answer_of(status, &text, path, words_on_404)
    }

    /// A multipart POST — the torrent routes' shape, the user's and the
    /// admin's. `longest` is the request's own ceiling: a seed check
    /// hashes files on the server.
    async fn post_multipart<T: DeserializeOwned>(
        &self,
        path: &str,
        form: Multipart,
        longest: Option<std::time::Duration>,
    ) -> Result<T, ApiError> {
        let url = self.endpoint(path)?;
        let (content_type, body) = form.finish();
        #[allow(unused_mut)]
        let mut req = self.http.request(Method::POST, url);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(longest) = longest {
            req = req.timeout(longest);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = longest;
        if let Some(token) = &self.token {
            req = req.header("x-access-token", token);
        }
        req = req.header("Content-Type", content_type).body(body);
        self.finish(req, path).await
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        self.send(Method::GET, path, None).await
    }

    async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> Result<T, ApiError> {
        self.send(Method::POST, path, Some(body)).await
    }

    // ── Endpoints ───────────────────────────────────────────────────────────
    //
    // Each endpoint is written once, async — that version is the browser
    // client. The `#[cfg]`-gated sync twin with the same name minus `_async`
    // is the native surface every existing caller keeps using; it parks the
    // worker thread via [`wait`] and nothing else.

    /// Authenticate. The async core doesn't store the token — a shared `&self`
    /// can't — so callers decide: the sync wrapper stores it on this client,
    /// the web worker rebuilds its client with [`Client::with_token`].
    pub async fn login_async(
        &self,
        username: &str,
        password: &str,
    ) -> Result<LoginResponse, ApiError> {
        self.post(
            "api/v1/auth/login",
            serde_json::json!({ "username": username, "password": password }),
        )
        .await
    }

    /// Authenticate WITHOUT storing the token — for callers holding the
    /// client behind an Arc (the setup wizard's worker), which rebuild a
    /// token-carrying client from the response instead.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn login_shared(
        &self,
        username: &str,
        password: &str,
    ) -> Result<LoginResponse, ApiError> {
        wait(self.login_async(username, password))
    }

    /// Authenticate and store the returned token on this client.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn login(&mut self, username: &str, password: &str) -> Result<LoginResponse, ApiError> {
        let resp = wait(self.login_async(username, password))?;
        self.token = Some(resp.token.clone());
        Ok(resp)
    }

    /// Capability bootstrap — "called once after login".
    pub async fn ping_async(&self) -> Result<Ping, ApiError> {
        self.get("api/v1/ping").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn ping(&self) -> Result<Ping, ApiError> {
        wait(self.ping_async())
    }

    /// The capability bootstrap for a federated peer: `/api/v1/ping` is
    /// off the federation allowlist, but the layered `GET /api` is on it
    /// and carries the same keys — the libraries the parent's key may
    /// read, and the flags a peer never gets to keep (contract clause 26).
    pub async fn ping_via_info_async(&self) -> Result<Ping, ApiError> {
        // The layered payload nests the flags and the libraries under
        // `user` and the transcode under `features`; the ping is composed
        // from them (mStream #932).
        let info: crate::api::types::LayeredInfo = self.get("api/").await?;
        Ok(Ping::from(info))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn ping_via_info(&self) -> Result<Ping, ApiError> {
        wait(self.ping_via_info_async())
    }

    /// The peers this user may browse through the server (contract clause
    /// 20): `GET /api/v1/federation/peers`, answered only while federation
    /// is on there.
    pub async fn federation_peers_async(&self) -> Result<Vec<PeerListing>, ApiError> {
        self.get::<PeerListingResponse>("api/v1/federation/peers").await.map(|r| r.peers)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn federation_peers(&self) -> Result<Vec<PeerListing>, ApiError> {
        wait(self.federation_peers_async())
    }

    /// `GET /api/v1/federation/peers/{id}/access` — direct access to one
    /// of this server's peers for the caller's own device (mStream #943).
    /// Always on the parent's plain client, never through a peer client's
    /// rewrite. `refresh` asks the parent to re-mint a token the peer just
    /// refused.
    pub async fn federation_access_async(
        &self,
        id: i64,
        refresh: bool,
    ) -> Result<crate::api::types::DirectAccessResponse, ApiError> {
        let path = if refresh {
            format!("api/v1/federation/peers/{id}/access?refresh=1")
        } else {
            format!("api/v1/federation/peers/{id}/access")
        };
        self.get(&path).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn federation_access(
        &self,
        id: i64,
        refresh: bool,
    ) -> Result<crate::api::types::DirectAccessResponse, ApiError> {
        wait(self.federation_access_async(id, refresh))
    }

    /// `GET /api/` — the server's version and API generations. The one
    /// endpoint that answers without auth, which is what lets the Manage
    /// Servers screen show a version for servers it holds no token for.
    pub async fn server_info_async(&self) -> Result<ServerInfo, ApiError> {
        self.get("api/").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn server_info(&self) -> Result<ServerInfo, ApiError> {
        wait(self.server_info_async())
    }

    /// Browse a directory.
    ///
    /// An empty string lists the libraries (vpaths); [`BEST_START`] asks the
    /// server to pick the most useful place instead.
    /// `pullMetadata` costs the server one batched query for the whole folder
    /// and buys durations, BPM and key for every row — without it a track
    /// queued from the file browser is a filename with no length, and Auto-DJ
    /// seeded from one has no tempo to match.
    pub async fn file_explorer_async(&self, directory: &str) -> Result<DirListing, ApiError> {
        if !self.plain_listings.load(Ordering::Relaxed) {
            let body =
                serde_json::json!({ "directory": directory, "pullMetadata": true });
            match self.post("api/v1/file-explorer", body).await {
                Ok(listing) => return Ok(listing),
                // The server validates this body against a schema that rejects
                // keys it doesn't know, so one too old to have the parameter
                // answers 400 rather than ignoring it. Browsing has to work
                // everywhere and the tags are a nicety, so ask once and then
                // stop asking.
                Err(ApiError::Server { status: 400, .. }) => {
                    self.plain_listings.store(true, Ordering::Relaxed);
                }
                Err(e) => return Err(e),
            }
        }
        self.post("api/v1/file-explorer", serde_json::json!({ "directory": directory })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn file_explorer(&self, directory: &str) -> Result<DirListing, ApiError> {
        wait(self.file_explorer_async(directory))
    }

    /// Every artist, or — under a mood filter (mStream #1092) — those most
    /// of whose songs match it. The filter rides in a POST body, as the
    /// genre kind does: a peer's proxy forwards a body, not a query string.
    /// Its [`MoodFilter::wire`] form: a level with no mood keeps the GET.
    pub async fn artists_async(&self, moods: MoodFilter) -> Result<Vec<String>, ApiError> {
        let moods = moods.wire();
        let r: ArtistsResponse = if moods.is_empty() {
            self.get("api/v1/db/artists").await?
        } else {
            self.post("api/v1/db/artists", serde_json::json!({ "moods": moods })).await?
        };
        Ok(r.artists)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn artists(&self) -> Result<Vec<String>, ApiError> {
        wait(self.artists_async(MoodFilter::NONE))
    }

    /// Every album, or those most of whose songs match `moods` — as
    /// [`Self::artists_async`].
    pub async fn albums_async(&self, moods: MoodFilter) -> Result<Vec<Album>, ApiError> {
        let moods = moods.wire();
        let r: AlbumsResponse = if moods.is_empty() {
            self.get("api/v1/db/albums").await?
        } else {
            self.post("api/v1/db/albums", serde_json::json!({ "moods": moods })).await?
        };
        Ok(r.albums)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn albums(&self) -> Result<Vec<Album>, ApiError> {
        wait(self.albums_async(MoodFilter::NONE))
    }

    pub async fn artist_albums_async(&self, artist: &str) -> Result<Vec<Album>, ApiError> {
        let r: AlbumsResponse = self
            .post("api/v1/db/artists-albums", serde_json::json!({ "artist": artist }))
            .await?;
        Ok(r.albums)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn artist_albums(&self, artist: &str) -> Result<Vec<Album>, ApiError> {
        wait(self.artist_albums_async(artist))
    }

    pub async fn album_songs_async(
        &self,
        album: &str,
        artist: Option<&str>,
    ) -> Result<Vec<Track>, ApiError> {
        let mut body = serde_json::json!({ "album": album });
        if let Some(artist) = artist {
            body["artist"] = serde_json::Value::String(artist.to_string());
        }
        self.post("api/v1/db/album-songs", body).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn album_songs(&self, album: &str, artist: Option<&str>) -> Result<Vec<Track>, ApiError> {
        wait(self.album_songs_async(album, artist))
    }

    /// Ask the Auto-DJ picker for one track matching the given constraints.
    ///
    /// The server answers 400 when nothing survives its fallback waterfall,
    /// when a sonic pool is empty or unanalysed, and when a key it does not
    /// know is sent — each with its own words in the body, and the DJ's
    /// failure taxonomy turns on them (auto-dj contract, clauses 25 and
    /// 30), so the error comes back whole rather than as an empty answer.
    pub async fn random_song_async(
        &self,
        request: &RandomSongRequest,
    ) -> Result<RandomSongsResponse, ApiError> {
        let body = serde_json::to_value(request)
            .map_err(|e| ApiError::Config(format!("could not encode request: {e}")))?;
        self.random_songs_raw_async(body).await
    }

    /// The body as JSON, for the DJ's capability filter (auto-dj contract,
    /// clause 25): the keys a server will not take are dropped before it
    /// is sent, and a rejection comes back whole to be learned from.
    pub async fn random_songs_raw_async(
        &self,
        body: serde_json::Value,
    ) -> Result<RandomSongsResponse, ApiError> {
        self.post("api/v1/db/random-songs", body).await
    }

    /// The layered `/api/` payload whole — the DJ's probe reads a server's
    /// version, its discovery readiness and its libraries off it (clause 19).
    pub async fn layered_info_async(&self) -> Result<LayeredInfo, ApiError> {
        self.get("api/").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn random_song(
        &self,
        request: &RandomSongRequest,
    ) -> Result<RandomSongsResponse, ApiError> {
        wait(self.random_song_async(request))
    }

    /// Tracks that sound like `filepath`, nearest first.
    ///
    /// Returns `None` when the server has discovery collection switched off —
    /// it answers 403 by house convention for a disabled feature, which is a
    /// configuration state rather than a failure the user can act on.
    pub async fn similar_tracks_async(
        &self,
        filepath: &str,
        limit: u32,
    ) -> Result<Option<SimilarTracksResponse>, ApiError> {
        let body = serde_json::json!({ "filePath": filepath, "limit": limit });
        match self.post("api/v1/discovery/local/similar/tracks", body).await {
            Ok(response) => Ok(Some(response)),
            Err(ApiError::Forbidden(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn similar_tracks(
        &self,
        filepath: &str,
        limit: u32,
    ) -> Result<Option<SimilarTracksResponse>, ApiError> {
        wait(self.similar_tracks_async(filepath, limit))
    }

    // ── The Discover page (discovery-page contract) ─────────────────────────
    //
    // No sync twins: the worker's shared shapers drive these through `wait`.
    // Unlike the similar routes above, a 403 is NOT folded into `Ok(None)`:
    // the room has to tell "switched off" and "scan pending" apart, and it
    // does so by re-pinging after an `ApiError::Forbidden` (clause 82).

    /// `POST /api/v1/discovery/taste` — one half of the room's answer (plan
    /// §3.1; the App asks the library and the peers apart, clause 30). The
    /// route is stateless: nothing is stored between calls.
    pub async fn taste_async(&self, body: &TasteRequest) -> Result<TasteResponse, ApiError> {
        let body = serde_json::to_value(body)
            .map_err(|e| ApiError::Config(format!("could not encode request: {e}")))?;
        self.post("api/v1/discovery/taste", body).await
    }

    // ── Discovery plug-ins: Keep a copy, Open elsewhere ────────────────────
    //
    // discovery-page clauses 100–149. Every call goes to the user's own
    // server ([`Client::send_plugin`]) and keeps the server's words for a
    // refusal; no sync twins — the worker's shapers drive these through
    // `wait`, the browser build awaits them.

    /// `GET /api/v1/discovery/plugins` — the plug-ins switched on for this
    /// caller and whether it may start jobs: the gate's listing half.
    pub async fn discovery_plugins_async(&self) -> Result<DiscoveryPluginsResponse, ApiError> {
        self.send_plugin(Method::GET, "api/v1/discovery/plugins", None).await
    }

    /// `GET /api/v1/discovery/collection/destination` — where copies land,
    /// and what the picker needs (clauses 105, 142).
    pub async fn collection_destination_async(&self) -> Result<CollectionDestinationView, ApiError> {
        self.send_plugin(Method::GET, "api/v1/discovery/collection/destination", None).await
    }

    /// `PUT /api/v1/discovery/collection/destination {destination}` — save
    /// where this account's copies land (`None`: back to the library
    /// default), answered with the new view; a place the server will not
    /// take is a 400 in its words (clause 144).
    pub async fn collection_destination_save_async(
        &self,
        destination: Option<&CollectionDestination>,
    ) -> Result<CollectionDestinationView, ApiError> {
        let body = serde_json::json!({ "destination": destination.map(CollectionDestination::shown) });
        self.send_plugin(Method::PUT, "api/v1/discovery/collection/destination", Some(body)).await
    }

    /// `POST /api/v1/discovery/plugins/{plugin}/jobs {recommendation,
    /// scope?, landing?, destination?}` — start a job on `recommendation`,
    /// sent exactly as given (a taste row as it arrived, clause 103). A song
    /// job sends no scope (the server's default). `landing` is a folder
    /// copy's ([`JobLanding::wire`]: none for the mirror, and none for any
    /// other scope — the route refuses one there). `destination` is the
    /// place the client showed (clause 145): `None` sends none (no check),
    /// `Some(None)` null — it showed nowhere; a server from before the key
    /// is asked again without it. `202` and `200` (a live job already
    /// covers it) both answer [`JobStartAnswer::Started`]; the server's 409
    /// `destination_changed` is an answer too — nothing started, and where
    /// files land now.
    pub async fn plugin_job_start_async(
        &self,
        plugin: &str,
        recommendation: &serde_json::Value,
        scope: Option<JobScope>,
        destination: Option<Option<&CollectionDestination>>,
        landing: Option<&JobLanding>,
    ) -> Result<JobStartAnswer, ApiError> {
        self.own_server()?;
        let mut body = serde_json::json!({ "recommendation": recommendation });
        if let Some(scope) = scope.filter(|s| *s != JobScope::Song) {
            body["scope"] = serde_json::Value::String(scope.as_str().to_string());
        }
        if scope == Some(JobScope::Folder)
            && let Some(landing) = landing.and_then(JobLanding::wire)
        {
            body["landing"] = landing;
        }
        if let Some(shown) = destination {
            body["destination"] = shown.map(CollectionDestination::shown).unwrap_or(serde_json::Value::Null);
        }
        let path = format!("api/v1/discovery/plugins/{}/jobs", urlencode(plugin));
        let (mut status, mut text) = read_answer(self.request(Method::POST, &path, Some(body.clone()), None)?).await?;
        // A server that has no pin refuses the key: asked once more without
        // it, it lands where the account's destination says at run time —
        // its jobs read as from before the pin (clause 145).
        if destination.is_some() && destination_unknown(status, &text) {
            if let Some(fields) = body.as_object_mut() {
                fields.remove("destination");
            }
            (status, text) = read_answer(self.request(Method::POST, &path, Some(body), None)?).await?;
        }
        if status == StatusCode::CONFLICT
            && let Some(changed) = destination_changed(&text)
        {
            return Ok(changed);
        }
        answer_of(status, &text, &path, true).map(|started| JobStartAnswer::Started(Box::new(started)))
    }

    /// `GET /api/v1/discovery/plugin-jobs?state=&limit=` — the caller's
    /// jobs, newest first.
    pub async fn plugin_jobs_async(&self, state: Option<JobState>, limit: Option<u32>) -> Result<PluginJobList, ApiError> {
        let mut query: Vec<String> = Vec::new();
        if let Some(state) = state.filter(|s| *s != JobState::Unknown) {
            query.push(format!("state={}", state.as_str()));
        }
        if let Some(limit) = limit {
            query.push(format!("limit={}", limit.clamp(1, 500)));
        }
        let path = if query.is_empty() {
            "api/v1/discovery/plugin-jobs".to_string()
        } else {
            format!("api/v1/discovery/plugin-jobs?{}", query.join("&"))
        };
        self.send_plugin(Method::GET, &path, None).await
    }

    /// `POST /api/v1/discovery/plugin-jobs/{id}/cancel` — a queued job is
    /// cancelled at once, a running one flagged; the server's 409 is its
    /// word that the job had already finished (clause 133), an answer, not
    /// a failure.
    pub async fn plugin_job_cancel_async(&self, id: i64) -> Result<CancelAnswer, ApiError> {
        let path = format!("api/v1/discovery/plugin-jobs/{id}/cancel");
        match self.send_plugin::<JobCancelled>(Method::POST, &path, Some(serde_json::json!({}))).await {
            Ok(answer) => Ok(CancelAnswer::Cancelled(Box::new(answer))),
            Err(ApiError::Server { status: 409, .. }) => Ok(CancelAnswer::AlreadyFinished),
            Err(e) => Err(e),
        }
    }

    /// `POST /api/v1/discovery/plugin-jobs/clear` — drop the caller's
    /// finished jobs (live ones stay; files are never touched).
    pub async fn plugin_jobs_clear_async(&self) -> Result<JobsCleared, ApiError> {
        self.send_plugin(Method::POST, "api/v1/discovery/plugin-jobs/clear", Some(serde_json::json!({}))).await
    }

    /// `POST /api/v1/discovery/plugin-jobs/lookup/batch` — each
    /// recommendation's keys and the caller's jobs under them, in input
    /// order, asked [`LOOKUP_BATCH_MAX`] at a time and put back together
    /// (clause 111). An answer short of its chunk is padded with empty
    /// lookups so every row keeps its place.
    pub async fn plugin_jobs_lookup_batch_async(&self, recommendations: &[serde_json::Value]) -> Result<Vec<JobLookup>, ApiError> {
        let mut out = Vec::with_capacity(recommendations.len());
        for chunk in recommendations.chunks(LOOKUP_BATCH_MAX) {
            let body = serde_json::json!({ "recommendations": chunk });
            let answer: JobLookupBatch =
                self.send_plugin(Method::POST, "api/v1/discovery/plugin-jobs/lookup/batch", Some(body)).await?;
            let mut results = answer.results;
            results.resize_with(chunk.len(), JobLookup::default);
            out.extend(results);
        }
        Ok(out)
    }

    /// `POST /api/v1/discovery/plugins/{plugin}/resolve` on a `links`
    /// plug-in: its links for `recommendation`, https only (clause 140).
    pub async fn plugin_links_async(&self, plugin: &str, recommendation: &serde_json::Value) -> Result<Vec<PluginLink>, ApiError> {
        let path = format!("api/v1/discovery/plugins/{}/resolve", urlencode(plugin));
        let answer: PluginResolveResponse =
            self.send_plugin(Method::POST, &path, Some(serde_json::json!({ "recommendation": recommendation }))).await?;
        Ok(answer.result.map(|r| r.links).unwrap_or_default().into_iter().filter(PluginLink::is_web).collect())
    }

    // ── The Peer recs room (peer-recommendations plan §3.1–3.6) ────────────
    //
    // Every call goes to the user's own server (the room is hidden in a peer
    // session) and has no sync twin: the door's shaper drives them
    // (`crate::api::peer_recs_door`).

    /// `POST /api/v1/discovery/taste` with the room's own body (taste
    /// generation 3, peer-recs contract §1.4): answered as Discover's ask.
    pub async fn taste_network_async(&self, body: &NetworkTasteRequest) -> Result<TasteResponse, ApiError> {
        self.own_server()?;
        let body = serde_json::to_value(body)
            .map_err(|e| ApiError::Config(format!("could not encode request: {e}")))?;
        self.post("api/v1/discovery/taste", body).await
    }

    /// `GET /api/v1/discovery/p2p/peers` — the strip (plan §3.2). A 403 is
    /// `Forbidden` (p2p off, or no account), a 404 `NotFound` (a server
    /// without the route).
    pub async fn p2p_peers_async(&self) -> Result<P2pPeersAnswer, ApiError> {
        self.send_plugin(Method::GET, "api/v1/discovery/p2p/peers", None).await
    }

    /// `POST /api/v1/admin/discovery/p2p/peer-dbs/add {endpointId}` — an
    /// admin's async Add (plan §3.2, §5.6). Every status but a 401 is an
    /// answer, the state read off a 200 or 202 body; no answer at all is
    /// status 0. The server's words are never carried: the strip draws
    /// only "adding…", "no room" or "try again".
    pub async fn p2p_peer_add_async(&self, endpoint_id: &str) -> Result<PeerAddAnswer, ApiError> {
        self.own_server()?;
        let path = "api/v1/admin/discovery/p2p/peer-dbs/add";
        let body = serde_json::json!({ "endpointId": endpoint_id });
        match read_answer(self.request(Method::POST, path, Some(body), None)?).await {
            Ok((StatusCode::UNAUTHORIZED, _)) => Err(ApiError::Unauthorized),
            Ok((status, text)) => Ok(PeerAddAnswer::of_reply(status.as_u16(), &text)),
            Err(ApiError::Network(_)) => Ok(PeerAddAnswer { status: 0, state: None }),
            Err(e) => Err(e),
        }
    }

    /// `POST /api/v1/discovery/plugins/{plugin}/resolve` on a preview
    /// plug-in: its clip for `recommendation`, sent as the lead came
    /// (plan §3.4). `Ok(None)` is `preview: null`, no clip for this lead; a
    /// plug-in's 429 stays `Server { status: 429 }` for the room's wait.
    pub async fn plugin_preview_async(
        &self,
        plugin: &str,
        recommendation: &serde_json::Value,
    ) -> Result<Option<PluginPreview>, ApiError> {
        let path = format!("api/v1/discovery/plugins/{}/resolve", urlencode(plugin));
        let answer: PreviewResolveResponse =
            self.send_plugin(Method::POST, &path, Some(serde_json::json!({ "recommendation": recommendation }))).await?;
        Ok(answer.into_preview())
    }

    /// `GET /api/v1/discovery/plugin-jobs/{id}` — one job as it stands:
    /// the lead sheet's Get it row, polled while the sheet is open.
    pub async fn plugin_job_async(&self, id: i64) -> Result<Option<PluginJob>, ApiError> {
        let answer: SingleJob = self.send_plugin(Method::GET, &format!("api/v1/discovery/plugin-jobs/{id}"), None).await?;
        Ok(answer.job)
    }

    /// `POST /api/v1/db/artists-albums` with the credit facts the Keep
    /// modal reckons "Only the albums you don't have" from (clause 107) —
    /// asked of whichever server this client is aimed at: a connected
    /// server's through its reach, the user's own through the session.
    pub async fn artist_album_rows_async(&self, artist: &str) -> Result<Vec<ArtistAlbumRow>, ApiError> {
        let rows: ArtistAlbumRows =
            self.post("api/v1/db/artists-albums", serde_json::json!({ "artist": artist })).await?;
        Ok(rows.albums)
    }

    /// `POST /api/v1/file-explorer/recursive {directory}` — every file
    /// under a folder the server plays, as library paths (on the federation
    /// allowlist): what a folder copy of it takes, before the copy's own
    /// rules ([`crate::api::types::plan_folder`]). Asked of whichever
    /// server this client is aimed at — a connected server's through its
    /// reach.
    pub async fn file_explorer_recursive_async(&self, directory: &str) -> Result<Vec<String>, ApiError> {
        let listed: Vec<serde_json::Value> =
            self.post("api/v1/file-explorer/recursive", serde_json::json!({ "directory": directory })).await?;
        Ok(listed.into_iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
    }

    /// `POST /api/v1/db/metadata/batch [filepath…]` — each file's tags (on
    /// the federation allowlist), in the order asked: a path the server has
    /// no row for comes back with none. What "By your layout" files a
    /// folder's songs by (keep-a-copy spec §6.5.3).
    pub async fn metadata_batch_tracks_async(&self, filepaths: &[String]) -> Result<Vec<Track>, ApiError> {
        let answer: std::collections::HashMap<String, serde_json::Value> =
            self.post("api/v1/db/metadata/batch", serde_json::json!(filepaths)).await?;
        Ok(filepaths
            .iter()
            .map(|path| {
                let metadata = answer
                    .get(path)
                    .and_then(|entry| entry.get("metadata"))
                    .filter(|m| m.is_object())
                    .and_then(|m| serde_json::from_value(m.clone()).ok())
                    .unwrap_or_default();
                Track { filepath: path.clone(), metadata }
            })
            .collect())
    }

    /// `POST /api/v1/db/album-songs` with every selector it takes: the
    /// album's name, its TRACK artist, its album artist and a year inside
    /// its range — what an album copy itself asks a connected server for,
    /// so the Keep modal's song count matches what the copy takes.
    pub async fn album_songs_by_async(
        &self,
        album: &str,
        artist: Option<&str>,
        album_artist: Option<&str>,
        year: Option<i32>,
    ) -> Result<Vec<Track>, ApiError> {
        let mut body = serde_json::json!({ "album": album });
        if let Some(artist) = artist {
            body["artist"] = serde_json::Value::String(artist.to_string());
        }
        if let Some(album_artist) = album_artist {
            body["album_artist"] = serde_json::Value::String(album_artist.to_string());
        }
        if let Some(year) = year {
            body["year"] = serde_json::Value::from(year);
        }
        self.post("api/v1/db/album-songs", body).await
    }

    /// A journey from one track to another through the embedding space.
    ///
    /// `length` counts the total rows including both seeds, so the answer is
    /// the queue. Like [`Client::similar_tracks`], `None` means the server has
    /// discovery switched off rather than that anything went wrong.
    pub async fn journey_async(
        &self,
        start: &str,
        end: &str,
        length: u32,
    ) -> Result<Option<JourneyResponse>, ApiError> {
        let body = serde_json::json!({
            "startFilePath": start,
            "endFilePath": end,
            "length": length.clamp(JOURNEY_MIN_LENGTH, JOURNEY_MAX_LENGTH),
        });
        match self.post("api/v1/discovery/local/path", body).await {
            Ok(response) => Ok(Some(response)),
            Err(ApiError::Forbidden(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn genres_async(&self) -> Result<Vec<Genre>, ApiError> {
        let r: GenresResponse = self.get("api/v1/db/genres").await?;
        Ok(r.genres)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn genres(&self) -> Result<Vec<Genre>, ApiError> {
        wait(self.genres_async())
    }

    /// One kind of genre (mStream #716's `source`), with the `sources` count
    /// that says whether there is a choice to offer. A POST where `genres`
    /// GETs: a peer's proxy forwards the body but no query string, and the
    /// filter has to reach the peer. A server that predates the filter
    /// ignores the field and answers every genre, without `sources`.
    pub async fn genre_list_async(&self, source: GenreSource) -> Result<GenresResponse, ApiError> {
        let body = match source.api_value() {
            Some(source) => serde_json::json!({ "source": source }),
            None => serde_json::json!({}),
        };
        self.post("api/v1/db/genres", body).await
    }

    /// Tracks in a genre — those linked to it from `source` alone, or every
    /// one for [`GenreSource::Both`].
    ///
    /// Deliberately the flat song list rather than albums-in-a-genre: the
    /// `/api/v1/db/genre/albums` route lives in mStream's velvet-stubs module
    /// and is only mounted when the server runs `ui: velvet`, so a general
    /// client cannot depend on it. Same story for the decade endpoints.
    pub async fn genre_songs_async(&self, genre: &str, source: GenreSource) -> Result<Vec<Track>, ApiError> {
        // The field only when it narrows: Both asks exactly as before.
        let mut body = serde_json::json!({ "genre": genre });
        if let Some(source) = source.api_value() {
            body["source"] = source.into();
        }
        self.post("api/v1/db/genre-songs", body).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn genre_songs(&self, genre: &str, source: GenreSource) -> Result<Vec<Track>, ApiError> {
        wait(self.genre_songs_async(genre, source))
    }

    /// The newest `limit` songs, or — under a mood filter (mStream #1095)
    /// — the newest `limit` that match it, each with its `moodMatch`. The
    /// filter beside the limit, and only when it filters: the route's
    /// schema takes the key from a server with scores alone, which is what
    /// the ping's `moodFilters` says.
    pub async fn recently_added_async(
        &self,
        limit: u32,
        moods: MoodFilter,
    ) -> Result<Vec<MoodSong>, ApiError> {
        let mut body = serde_json::json!({ "limit": limit });
        if !moods.is_empty() {
            body["moods"] = serde_json::json!(moods.wire());
        }
        self.post("api/v1/db/recent/added", body).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn recently_added(&self, limit: u32) -> Result<Vec<Track>, ApiError> {
        let songs = wait(self.recently_added_async(limit, MoodFilter::NONE))?;
        Ok(songs.into_iter().map(|song| song.track).collect())
    }

    /// The songs the user rated, highest first — or those of them that
    /// match a mood filter, each with its `moodMatch`, in the same order. A
    /// plain GET unfiltered; filtered, the filter in a POST body, as the
    /// phone asks. A bare array either way.
    pub async fn rated_async(&self, moods: MoodFilter) -> Result<Vec<MoodSong>, ApiError> {
        let moods = moods.wire();
        if moods.is_empty() {
            self.get("api/v1/db/rated").await
        } else {
            self.post("api/v1/db/rated", serde_json::json!({ "moods": moods })).await
        }
    }

    /// The signed-in user's play history, newest first — mStream's
    /// `stats/recently-played`, `limit` required. A caller with no user
    /// there (a federation key, a guest) is answered with an empty list.
    pub async fn recently_played_async(&self, limit: u32) -> Result<Vec<Track>, ApiError> {
        self.post("api/v1/db/stats/recently-played", serde_json::json!({ "limit": limit })).await
    }

    /// The user's most played tracks, most first — `stats/most-played`.
    pub async fn most_played_async(&self, limit: u32) -> Result<Vec<Track>, ApiError> {
        self.post("api/v1/db/stats/most-played", serde_json::json!({ "limit": limit })).await
    }

    /// Report a batch of finished plays (play-reporting contract, clause
    /// 8): the Stats API's write side. A caller with no account there — a
    /// federation key, a guest — is refused with 403.
    pub async fn report_plays_async(
        &self,
        body: serde_json::Value,
    ) -> Result<crate::api::types::PlaysAnswer, ApiError> {
        self.post("api/v1/stats/plays", body).await
    }

    /// The legacy thirty-second scrobble, for a server without the Stats
    /// API (clause 10): one play of `filepath`, counted by decree.
    pub async fn scrobble_async(&self, filepath: &str) -> Result<(), ApiError> {
        let _: serde_json::Value =
            self.post("api/v1/lastfm/scrobble-by-filepath", serde_json::json!({ "filePath": filepath })).await?;
        Ok(())
    }

    /// Metadata for one track — used to fill the engine's duration hint
    /// without making it probe the remote stream.
    pub async fn metadata_async(&self, filepath: &str) -> Result<Track, ApiError> {
        self.post("api/v1/db/metadata", serde_json::json!({ "filepath": filepath })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn metadata(&self, filepath: &str) -> Result<Track, ApiError> {
        wait(self.metadata_async(filepath))
    }

    pub async fn search_async(&self, query: &str) -> Result<SearchResults, ApiError> {
        self.post("api/v1/db/search", serde_json::json!({ "search": query })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn search(&self, query: &str) -> Result<SearchResults, ApiError> {
        wait(self.search_async(query))
    }

    pub async fn playlists_async(&self) -> Result<Vec<PlaylistSummary>, ApiError> {
        self.get("api/v1/playlist/getall").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn playlists(&self) -> Result<Vec<PlaylistSummary>, ApiError> {
        wait(self.playlists_async())
    }

    pub async fn playlist_load_async(&self, name: &str) -> Result<Vec<Track>, ApiError> {
        self.post(
            "api/v1/playlist/load",
            serde_json::json!({ "playlistname": name }),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn playlist_load(&self, name: &str) -> Result<Vec<Track>, ApiError> {
        wait(self.playlist_load_async(name))
    }

    /// Write `files` to the playlist called `title`, creating it or replacing
    /// its contents outright — the server's save is an overwrite, not an
    /// append, and it says so by taking the whole list every time.
    ///
    /// The reply is `{}`, so there is nothing to read back; the unit type is
    /// what says the call is only worth its success.
    pub async fn playlist_save_async(
        &self,
        title: &str,
        files: &[String],
    ) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .post(
                "api/v1/playlist/save",
                serde_json::json!({ "title": title, "songs": files }),
            )
            .await?;
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn playlist_save(&self, title: &str, files: &[String]) -> Result<(), ApiError> {
        wait(self.playlist_save_async(title, files))
    }

    /// Create an EMPTY playlist. The server answers 400 when the name is
    /// already taken; the error carries its words.
    /// Rate a track on the server's 0–10 scale, `None` to clear
    /// (track-actions contract, clause 10). The path is the vpath-relative
    /// one a listing carries.
    pub async fn rate_song_async(&self, filepath: &str, rating: Option<u32>) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .post("api/v1/db/rate-song", serde_json::json!({ "filepath": filepath, "rating": rating }))
            .await?;
        Ok(())
    }

    /// Append a track to a playlist — the server creates the playlist when
    /// it does not exist yet (track-actions contract, clause 12).
    pub async fn playlist_add_song_async(&self, playlist: &str, song: &str) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .post("api/v1/playlist/add-song", serde_json::json!({ "playlist": playlist, "song": song }))
            .await?;
        Ok(())
    }

    pub async fn playlist_new_async(&self, title: &str) -> Result<(), ApiError> {
        let _: serde_json::Value =
            self.post("api/v1/playlist/new", serde_json::json!({ "title": title })).await?;
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn playlist_new(&self, title: &str) -> Result<(), ApiError> {
        wait(self.playlist_new_async(title))
    }

    /// Rename a playlist. The route arrived in mStream 5.16.0 — an older
    /// server 404s, which callers word as the missing feature it is.
    pub async fn playlist_rename_async(&self, from: &str, to: &str) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .post(
                "api/v1/playlist/rename",
                serde_json::json!({ "oldName": from, "newName": to }),
            )
            .await?;
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn playlist_rename(&self, from: &str, to: &str) -> Result<(), ApiError> {
        wait(self.playlist_rename_async(from, to))
    }

    pub async fn playlist_delete_async(&self, name: &str) -> Result<(), ApiError> {
        let _: serde_json::Value = self
            .post("api/v1/playlist/delete", serde_json::json!({ "playlistname": name }))
            .await?;
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn playlist_delete(&self, name: &str) -> Result<(), ApiError> {
        wait(self.playlist_delete_async(name))
    }

    // ── Torrents (docs/ux-contracts/add-torrent.md) ─────────────────────────

    /// Whether this server takes a torrent from this user, and why not
    /// when it doesn't — the Add-torrent room's gate (no ping flag exists).
    /// Asked with an empty path: the global gates only; the per-library
    /// mapping is `/torrent/add`'s own check.
    pub async fn torrent_preflight_async(&self) -> Result<TorrentPreflight, ApiError> {
        self.get("api/v1/torrent/preflight?path=").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn torrent_preflight(&self) -> Result<TorrentPreflight, ApiError> {
        wait(self.torrent_preflight_async())
    }

    /// Per-library destination templates. Best-effort for callers: an
    /// older server without the route answers 404, and the legacy
    /// `Artist/Album` layout still applies.
    pub async fn torrent_path_templates_async(&self) -> Result<TorrentTemplates, ApiError> {
        self.get("api/v1/torrent/path-templates").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn torrent_path_templates(&self) -> Result<TorrentTemplates, ApiError> {
        wait(self.torrent_path_templates_async())
    }

    /// Ask the server to read artist/album/year out of a `.torrent`.
    /// `vpath` lets the server use that library's tag knowledge.
    pub async fn torrent_auto_detect_async(
        &self,
        bytes: &[u8],
        filename: &str,
        vpath: Option<&str>,
    ) -> Result<TorrentDetect, ApiError> {
        let mut form = Multipart::new();
        if let Some(vpath) = vpath.filter(|v| !v.is_empty()) {
            form.field("vpath", vpath);
        }
        form.file("torrentFile", filename, bytes);
        self.post_multipart("api/v1/torrent/auto-detect", form, Some(DETECT_TIMEOUT)).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn torrent_auto_detect(
        &self,
        bytes: &[u8],
        filename: &str,
        vpath: Option<&str>,
    ) -> Result<TorrentDetect, ApiError> {
        wait(self.torrent_auto_detect_async(bytes, filename, vpath))
    }

    /// Are the torrent's files already on disk somewhere the user can
    /// see? Scans every library the user has (the server intersects with
    /// their access), and seeds outright when everything is there.
    pub async fn torrent_seed_existing_async(
        &self,
        bytes: &[u8],
        filename: &str,
    ) -> Result<SeedCheck, ApiError> {
        let mut form = Multipart::new();
        form.file("torrentFile", filename, bytes);
        self.post_multipart("api/v1/torrent/seed-existing", form, Some(DETECT_TIMEOUT)).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn torrent_seed_existing(&self, bytes: &[u8], filename: &str) -> Result<SeedCheck, ApiError> {
        wait(self.torrent_seed_existing_async(bytes, filename))
    }

    /// Hand the torrent to the server's client, to land at
    /// `<vpath>/<sub_path>/<directory_name>`.
    pub async fn torrent_add_async(&self, req: &TorrentAddRequest) -> Result<TorrentAdded, ApiError> {
        let mut form = Multipart::new();
        form.field("vpath", &req.vpath);
        if !req.sub_path.is_empty() {
            form.field("subPath", &req.sub_path);
        }
        form.field("directoryName", &req.directory_name);
        form.field("renameRoot", if req.rename_root { "true" } else { "false" });
        match &req.source {
            TorrentSource::Magnet(magnet) => {
                form.field("magnet", magnet);
            }
            TorrentSource::File { name, bytes } => {
                form.file("torrentFile", name, bytes);
            }
        }
        self.post_multipart("api/v1/torrent/add", form, Some(DETECT_TIMEOUT)).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn torrent_add(&self, req: &TorrentAddRequest) -> Result<TorrentAdded, ApiError> {
        wait(self.torrent_add_async(req))
    }

    /// The shape of a track, for drawing under the progress bar.
    ///
    /// `None` is every flavour of "there isn't one", and none of them is an
    /// error the user can do anything about:
    ///
    /// * **503** — the server has no ffmpeg. That is a property of the
    ///   server, not the track, so it latches: every later call short-
    ///   circuits and the session costs one wasted request rather than one
    ///   per track.
    /// * **500** — ffmpeg's own verdict on this content. The server writes a
    ///   failure marker and will answer the same way forever, so this is a
    ///   settled answer rather than something to retry.
    /// * **404** — not in the database, or a federated track: mStream's
    ///   federation stream puts waveforms out of scope deliberately, so a
    ///   peer's track simply has no shape to fetch.
    ///
    /// The first call for a track the server hasn't seen can take as long as
    /// ffmpeg takes to decode it — up to 30 seconds. Callers must treat this
    /// as an enhancement that may arrive late, or never.
    pub async fn waveform_async(&self, filepath: &str) -> Result<Option<Vec<u8>>, ApiError> {
        if self.no_waveforms.load(Ordering::Relaxed) {
            return Ok(None);
        }
        // A vpath contains slashes, spaces and anything else a filename can,
        // and this is the one endpoint here that takes one as a query
        // parameter rather than in a JSON body.
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("filepath", filepath)
            .finish();
        let path = format!("api/v1/db/waveform?{query}");
        #[cfg(not(target_arch = "wasm32"))]
        let sent =
            self.send_within::<WaveformResponse>(Method::GET, &path, None, Some(DECODE_TIMEOUT))
                .await;
        #[cfg(target_arch = "wasm32")]
        let sent = self.get::<WaveformResponse>(&path).await;
        match sent {
            // An empty array is "nothing to draw", not a flat line.
            Ok(response) => Ok((!response.waveform.is_empty()).then_some(response.waveform)),
            Err(ApiError::Server { status: 503, .. }) => {
                self.no_waveforms.store(true, Ordering::Relaxed);
                Ok(None)
            }
            Err(ApiError::Server { status: 500, .. })
            | Err(ApiError::NotFound(_))
            | Err(ApiError::Forbidden(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn waveform(&self, filepath: &str) -> Result<Option<Vec<u8>>, ApiError> {
        wait(self.waveform_async(filepath))
    }

    /// The cover image a track's `album-art` metadata names — raw bytes,
    /// whatever format the server holds it in. `small` asks for the
    /// server's 256 px copy instead of the original (see
    /// [`urls::album_art_url`]).
    ///
    /// This is one of the client's two non-JSON GETs (the logs download is
    /// the other), so it does its own small
    /// version of [`Client::send`]: same header auth, same status mapping,
    /// but the body stays bytes instead of being read as text.
    pub async fn album_art_async(&self, file: &str, small: bool) -> Result<Vec<u8>, ApiError> {
        let url = self.art_url(file, small)?;
        let mut req = self.http.get(&url);
        if let Some(token) = &self.token {
            req = req.header("x-access-token", token);
        }

        let resp = req.send().await.map_err(unreached)?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(unreached)?;

        match status {
            StatusCode::UNAUTHORIZED => Err(ApiError::Unauthorized),
            StatusCode::NOT_FOUND => Err(ApiError::NotFound(format!("album-art/{file}"))),
            s if !s.is_success() => Err(ApiError::Server {
                status: s.as_u16(),
                message: extract_error(&String::from_utf8_lossy(&bytes)),
            }),
            _ => Ok(bytes.to_vec()),
        }
    }

    /// Where [`Client::album_art_async`] asks for `file`: the server's own
    /// `/album-art/<file>`; aimed at a federated peer, the parent's art
    /// proxy, `/api/v1/federation/peers/{id}/art/<file>?compress=l`
    /// ([`urls::peer_art_url`]); a peer over its own tunnel, its own
    /// `/album-art/<file>?compress=l` ([`urls::direct_peer_art_url`]). A
    /// peer's cover is its 256 px rendition either way. The server's own
    /// cover is its 256 px copy when `small` asks (a wall cell, a queue row:
    /// performance audit #92), else the original.
    pub fn art_url(&self, file: &str, small: bool) -> Result<String, ApiError> {
        let url = match self.peer {
            Some(peer) => urls::peer_art_url(&self.server(), peer, file),
            None if self.compressed_art => urls::direct_peer_art_url(&self.server(), file),
            None => urls::album_art_url(&self.server(), file, small),
        }
        .map_err(ApiError::Config)?;
        Ok(urls::with_local_token(url, self.local_token.as_deref()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn album_art(&self, file: &str, small: bool) -> Result<Vec<u8>, ApiError> {
        wait(self.album_art_async(file, small))
    }

    // ── Stream URLs ─────────────────────────────────────────────────────────

    /// Direct (untranscoded) stream URL for a track's vpath.
    pub fn media_url(&self, filepath: &str) -> Result<String, ApiError> {
        urls::media_url(&self.server(), filepath, self.token.as_deref())
            .map(|url| urls::with_local_token(url, self.local_token.as_deref()))
            .map_err(ApiError::Config)
    }

    /// Transcoded stream URL. The codec is always explicit — see
    /// [`urls::TranscodeCodec`].
    pub fn transcode_url(
        &self,
        filepath: &str,
        codec: TranscodeCodec,
        bitrate: Option<&str>,
    ) -> Result<String, ApiError> {
        urls::transcode_url(&self.server(), filepath, codec, bitrate, self.token.as_deref())
            .map(|url| urls::with_local_token(url, self.local_token.as_deref()))
            .map_err(ApiError::Config)
    }

    // ── Setup-wizard admin endpoints ────────────────────────────────────────
    //
    // All of these sit behind the admin guard. On a fresh install with zero
    // accounts every request is authenticated as an implicit admin, which is
    // exactly the window the setup wizard runs in; once it creates the first
    // user it logs in and keeps going with the token.

    /// The library folders the server already has, as vpath name → entry.
    /// BTreeMap so a reopened wizard lists them in a stable order.
    pub async fn admin_directories_async(
        &self,
    ) -> Result<std::collections::BTreeMap<String, crate::api::types::AdminDirEntry>, ApiError>
    {
        self.get("api/v1/admin/directories").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_directories(
        &self,
    ) -> Result<std::collections::BTreeMap<String, crate::api::types::AdminDirEntry>, ApiError>
    {
        wait(self.admin_directories_async())
    }

    /// Add a library folder. `vpath` is the short name apps see
    /// (`^[a-zA-Z0-9-]+$` server-side); the server queues a scan on its own.
    pub async fn admin_add_directory_async(
        &self,
        directory: &str,
        vpath: &str,
    ) -> Result<serde_json::Value, ApiError> {
        self.send(
            Method::PUT,
            "api/v1/admin/directory",
            Some(serde_json::json!({ "directory": directory, "vpath": vpath })),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_add_directory(
        &self,
        directory: &str,
        vpath: &str,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_add_directory_async(directory, vpath))
    }

    /// Remove a library folder by vpath. The files stay on disk; the server
    /// drops the library (and, on its next scan, its tracks) from the database.
    pub async fn admin_remove_directory_async(
        &self,
        vpath: &str,
    ) -> Result<serde_json::Value, ApiError> {
        self.send(
            Method::DELETE,
            "api/v1/admin/directory",
            Some(serde_json::json!({ "vpath": vpath })),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_remove_directory(&self, vpath: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_remove_directory_async(vpath))
    }

    /// A library's follow-symlinks flag. Takes effect on that library's
    /// next scan — the server says so, and so does the UI.
    pub async fn admin_set_follow_symlinks_async(
        &self,
        vpath: &str,
        follow: bool,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(
            "api/v1/admin/directory/follow-symlinks",
            serde_json::json!({ "vpath": vpath, "followSymlinks": follow }),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_set_follow_symlinks(
        &self,
        vpath: &str,
        follow: bool,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_set_follow_symlinks_async(vpath, follow))
    }

    /// The ADMIN file explorer: any directory on the server's own disk (the
    /// public one only walks the libraries). `~` is the server user's home,
    /// resolved server-side; the listing's `path` is the absolute form.
    pub async fn admin_file_explorer_async(&self, directory: &str) -> Result<DirListing, ApiError> {
        self.post("api/v1/admin/file-explorer", serde_json::json!({ "directory": directory }))
            .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_file_explorer(&self, directory: &str) -> Result<DirListing, ApiError> {
        wait(self.admin_file_explorer_async(directory))
    }

    /// Create a user. The wizard's first user is `admin: true` with every
    /// vpath — creating it is what closes the fresh install's open window.
    pub async fn admin_create_user_async(
        &self,
        username: &str,
        password: &str,
        vpaths: &[String],
        admin: bool,
    ) -> Result<serde_json::Value, ApiError> {
        self.send(
            Method::PUT,
            "api/v1/admin/users",
            Some(serde_json::json!({
                "username": username,
                "password": password,
                "vpaths": vpaths,
                "admin": admin,
            })),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_create_user(
        &self,
        username: &str,
        password: &str,
        vpaths: &[String],
        admin: bool,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_create_user_async(username, password, vpaths, admin))
    }

    /// Set the auto-update posture: `notify`, `stage` or `auto`.
    pub async fn admin_update_mode_async(&self, mode: &str) -> Result<serde_json::Value, ApiError> {
        self.post("api/v1/admin/update/settings", serde_json::json!({ "mode": mode })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_update_mode(&self, mode: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_update_mode_async(mode))
    }

    /// Toggle server-side audio (the jukebox this very binary provides).
    pub async fn admin_auto_boot_audio_async(
        &self,
        enabled: bool,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(
            "api/v1/admin/config/auto-boot-server-audio",
            serde_json::json!({ "autoBootServerAudio": enabled }),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_auto_boot_audio(&self, enabled: bool) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_auto_boot_audio_async(enabled))
    }

    /// Toggle the discovery network. Enabling may make the server download
    /// its p2p sidecar before answering, so give it the decode ceiling
    /// rather than the ordinary request timeout.
    pub async fn admin_discovery_enabled_async(
        &self,
        enabled: bool,
    ) -> Result<serde_json::Value, ApiError> {
        let body = serde_json::json!({ "enabled": enabled });
        #[cfg(not(target_arch = "wasm32"))]
        return self
            .send_within(
                Method::POST,
                "api/v1/admin/discovery/p2p/enabled",
                Some(body),
                Some(DECODE_TIMEOUT),
            )
            .await;
        #[cfg(target_arch = "wasm32")]
        return self.post("api/v1/admin/discovery/p2p/enabled", body).await;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_discovery_enabled(&self, enabled: bool) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_discovery_enabled_async(enabled))
    }

    /// Toggle federation — the invite system for sharing libraries with
    /// paired servers.
    pub async fn admin_federation_enabled_async(
        &self,
        enabled: bool,
    ) -> Result<serde_json::Value, ApiError> {
        self.post("api/v1/admin/federation", serde_json::json!({ "enabled": enabled })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_enabled(&self, enabled: bool) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_enabled_async(enabled))
    }

    /// Quick Connect state + pairing ticket (admin).
    pub async fn admin_iroh_async(&self) -> Result<IrohStatus, ApiError> {
        self.get("api/v1/admin/iroh").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_iroh(&self) -> Result<IrohStatus, ApiError> {
        wait(self.admin_iroh_async())
    }

    // ── The discovery network (P2P), route for route with the webapp's
    //    Discovery page. Everything here is admin-gated. ───────────────────

    pub async fn admin_discovery_status_async(&self) -> Result<DiscoveryStatus, ApiError> {
        self.get("api/v1/admin/discovery/p2p/status").await
    }

    /// The catalog. `include_incompatible` lifts the server's hide-by-default
    /// filter on peers whose embedding model cannot serve this server.
    pub async fn admin_discovery_catalog_async(
        &self,
        include_incompatible: bool,
    ) -> Result<DiscoveryCatalog, ApiError> {
        let path = if include_incompatible {
            "api/v1/admin/discovery/p2p/catalog?includeIncompatible=1"
        } else {
            "api/v1/admin/discovery/p2p/catalog"
        };
        self.get(path).await
    }

    /// The discovery log ring past `since` (0 = everything it holds).
    pub async fn admin_discovery_activity_async(
        &self,
        since: u64,
    ) -> Result<DiscoveryActivity, ApiError> {
        self.get(&format!("api/v1/admin/discovery/p2p/activity?since={since}")).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_discovery_activity(&self, since: u64) -> Result<DiscoveryActivity, ApiError> {
        wait(self.admin_discovery_activity_async(since))
    }

    /// The server's main log ring past `since` (0 = everything it holds).
    /// The route has no level or limit parameter, so the player filters.
    pub async fn admin_logs_recent_async(&self, since: u64) -> Result<LogTail, ApiError> {
        self.get(&format!("api/v1/admin/logs/recent?since={since}")).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_logs_recent(&self, since: u64) -> Result<LogTail, ApiError> {
        wait(self.admin_logs_recent_async(since))
    }

    /// The server's log files as one zip, the bytes exactly as they came.
    /// mStream streams the archive after its headers are out, so a 200
    /// can still end short: the caller checks the zip's shape before it
    /// trusts it. A server that writes no log files answers an empty zip,
    /// and one older than the route answers 404.
    pub async fn admin_logs_download_async(&self) -> Result<Vec<u8>, ApiError> {
        self.get_bytes("api/v1/admin/logs/download", download_ceiling()).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_logs_download(&self) -> Result<Vec<u8>, ApiError> {
        wait(self.admin_logs_download_async())
    }

    /// Join the discovery network, optionally opening the federation
    /// request inbox in the same breath (which turns federation on). The
    /// server may download its sidecar before answering, so this gets the
    /// decode ceiling like [`Client::admin_discovery_enabled_async`].
    pub async fn admin_discovery_join_network_async(
        &self,
        accept_requests: bool,
    ) -> Result<serde_json::Value, ApiError> {
        let body = if accept_requests {
            serde_json::json!({ "enabled": true, "acceptFederationRequests": true })
        } else {
            serde_json::json!({ "enabled": true })
        };
        #[cfg(not(target_arch = "wasm32"))]
        return self
            .send_within(
                Method::POST,
                "api/v1/admin/discovery/p2p/enabled",
                Some(body),
                Some(DECODE_TIMEOUT),
            )
            .await;
        #[cfg(target_arch = "wasm32")]
        return self.post("api/v1/admin/discovery/p2p/enabled", body).await;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_discovery_join_network(
        &self,
        accept_requests: bool,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_discovery_join_network_async(accept_requests))
    }

    /// The server's name on the network (1–64 chars, no `|`). The server
    /// re-announces at once when a snapshot is published.
    pub async fn admin_discovery_set_name_async(
        &self,
        name: &str,
    ) -> Result<serde_json::Value, ApiError> {
        self.post("api/v1/admin/discovery/p2p/name", serde_json::json!({ "name": name })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_discovery_set_name(&self, name: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_discovery_set_name_async(name))
    }

    /// The catalog blurb beside the name (up to 180 chars, no `|`).
    pub async fn admin_discovery_set_description_async(
        &self,
        description: &str,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(
            "api/v1/admin/discovery/p2p/description",
            serde_json::json!({ "description": description }),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_discovery_set_description(
        &self,
        description: &str,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_discovery_set_description_async(description))
    }

    /// Befriend a server by its endpoint ticket (or bare endpoint id),
    /// persisted to the config so the friendship survives restarts.
    pub async fn admin_discovery_befriend_async(
        &self,
        peer: &str,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(
            "api/v1/admin/discovery/p2p/join",
            serde_json::json!({ "peer": peer, "persist": true }),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_discovery_befriend(&self, peer: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_discovery_befriend_async(peer))
    }

    /// Download (or refresh) a catalog peer's snapshot. The server answers
    /// when the verified transfer is done — minutes, across networks — so
    /// this call carries its own ceiling. A manual download arrives pinned.
    pub async fn admin_discovery_fetch_async(
        &self,
        endpoint_id: &str,
    ) -> Result<serde_json::Value, ApiError> {
        let body = serde_json::json!({ "endpointId": endpoint_id });
        #[cfg(not(target_arch = "wasm32"))]
        return self
            .send_within(
                Method::POST,
                "api/v1/admin/discovery/p2p/peer-dbs/fetch",
                Some(body),
                Some(FETCH_TIMEOUT),
            )
            .await;
        #[cfg(target_arch = "wasm32")]
        return self.post("api/v1/admin/discovery/p2p/peer-dbs/fetch", body).await;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_discovery_fetch(&self, endpoint_id: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_discovery_fetch_async(endpoint_id))
    }

    /// Pin (rotation immunity) or unpin a held snapshot.
    pub async fn admin_discovery_pin_async(
        &self,
        endpoint_id: &str,
        pinned: bool,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(
            "api/v1/admin/discovery/p2p/peer-dbs/pin",
            serde_json::json!({ "endpointId": endpoint_id, "pinned": pinned }),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_discovery_pin(
        &self,
        endpoint_id: &str,
        pinned: bool,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_discovery_pin_async(endpoint_id, pinned))
    }

    /// The one-argument peer actions: remove a snapshot, forget, block,
    /// unblock.
    pub async fn admin_discovery_peer_async(
        &self,
        action: PeerAction,
        endpoint_id: &str,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(action.path(), serde_json::json!({ "endpointId": endpoint_id })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_discovery_peer(
        &self,
        action: PeerAction,
        endpoint_id: &str,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_discovery_peer_async(action, endpoint_id))
    }

    /// One of the numeric settings; the server validates the bounds.
    pub async fn admin_discovery_setting_async(
        &self,
        setting: DiscoverySetting,
        value: u64,
    ) -> Result<serde_json::Value, ApiError> {
        let (path, key) = setting.route();
        let mut body = serde_json::Map::new();
        body.insert(key.to_string(), serde_json::json!(value));
        self.post(path, serde_json::Value::Object(body)).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_discovery_setting(
        &self,
        setting: DiscoverySetting,
        value: u64,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_discovery_setting_async(setting, value))
    }

    /// Federation's state (admin) — the discovery room reads `available`
    /// to decide whether "ask to federate" exists on this platform.
    pub async fn admin_federation_async(&self) -> Result<FederationParams, ApiError> {
        self.get("api/v1/admin/federation").await
    }

    /// Pairing requests in both directions — the catalog's relationship
    /// column derives from them.
    pub async fn admin_federation_requests_async(&self) -> Result<FederationRequests, ApiError> {
        self.get("api/v1/admin/federation/requests").await
    }

    /// Ask a discovery peer to federate: an optional message (≤ 500 chars)
    /// and the libraries offered back if they accept. No access changes
    /// hands now — 409 when a request is already open with that peer.
    pub async fn admin_federation_request_send_async(
        &self,
        endpoint_id: &str,
        offer_vpaths: &[String],
        message: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        let mut body = serde_json::json!({ "endpointId": endpoint_id, "offerVpaths": offer_vpaths });
        if let Some(message) = message.map(str::trim).filter(|m| !m.is_empty()) {
            body["message"] = serde_json::json!(message);
        }
        self.post("api/v1/admin/federation/requests", body).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_request_send(
        &self,
        endpoint_id: &str,
        offer_vpaths: &[String],
        message: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_request_send_async(endpoint_id, offer_vpaths, message))
    }

    // ── The rest of federation's admin surface: keys, requests, peers ──────

    /// The keys minted here, each with its swap-ready ticket while the
    /// endpoint runs.
    pub async fn admin_federation_keys_async(&self) -> Result<Vec<FederationKey>, ApiError> {
        self.get("api/v1/admin/federation/keys").await
    }

    /// Mint a read-only key for `vpaths` (1–64-char name); `expires_at` is
    /// ISO 8601 in the future, or None for never.
    pub async fn admin_federation_mint_async(
        &self,
        name: &str,
        vpaths: &[String],
        limits: &FederationLimits,
        expires_at: Option<&str>,
    ) -> Result<MintedKey, ApiError> {
        let mut body = serde_json::json!({
            "name": name,
            "vpaths": vpaths,
            "streamKbps": limits.stream_kbps,
            "dailyMb": limits.daily_mb,
            "maxStreams": limits.max_streams,
        });
        if let Some(expires_at) = expires_at {
            body["expiresAt"] = serde_json::json!(expires_at);
        }
        self.post("api/v1/admin/federation/keys", body).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_mint(
        &self,
        name: &str,
        vpaths: &[String],
        limits: &FederationLimits,
        expires_at: Option<&str>,
    ) -> Result<MintedKey, ApiError> {
        wait(self.admin_federation_mint_async(name, vpaths, limits, expires_at))
    }

    /// A key's limits, applied from its next request; the expiry is
    /// tri-state so a limit tweak never restarts an expiry clock by accident.
    pub async fn admin_federation_key_limits_async(
        &self,
        id: i64,
        limits: &FederationLimits,
        expiry: ExpiryChange,
    ) -> Result<serde_json::Value, ApiError> {
        let mut body = serde_json::json!({
            "streamKbps": limits.stream_kbps,
            "dailyMb": limits.daily_mb,
            "maxStreams": limits.max_streams,
        });
        match expiry {
            ExpiryChange::Keep => {}
            ExpiryChange::Never => body["expiresAt"] = serde_json::Value::Null,
            ExpiryChange::At(iso) => body["expiresAt"] = serde_json::json!(iso),
        }
        self.post(&format!("api/v1/admin/federation/keys/{id}/limits"), body).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_key_limits(
        &self,
        id: i64,
        limits: &FederationLimits,
        expiry: ExpiryChange,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_key_limits_async(id, limits, expiry))
    }

    /// Revoke a key: live streams on it are cut at once.
    pub async fn admin_federation_key_revoke_async(
        &self,
        id: i64,
    ) -> Result<serde_json::Value, ApiError> {
        self.send(Method::DELETE, &format!("api/v1/admin/federation/keys/{id}"), None).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_key_revoke(&self, id: i64) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_key_revoke_async(id))
    }

    /// Let the ticket be claimed again (the friend reinstalled).
    pub async fn admin_federation_key_reset_binding_async(
        &self,
        id: i64,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(&format!("api/v1/admin/federation/keys/{id}/reset-binding"), serde_json::json!({}))
            .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_key_reset_binding(
        &self,
        id: i64,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_key_reset_binding_async(id))
    }

    /// Accept an inbound request: mint for `vpaths` and send the ticket
    /// back; `accept_their_offer` also takes what they offered.
    pub async fn admin_federation_request_accept_async(
        &self,
        id: i64,
        vpaths: &[String],
        limits: &FederationLimits,
        expires_at: Option<&str>,
        accept_their_offer: bool,
    ) -> Result<serde_json::Value, ApiError> {
        let mut body = serde_json::json!({
            "vpaths": vpaths,
            "streamKbps": limits.stream_kbps,
            "dailyMb": limits.daily_mb,
            "maxStreams": limits.max_streams,
            "acceptTheirOffer": accept_their_offer,
        });
        if let Some(expires_at) = expires_at {
            body["expiresAt"] = serde_json::json!(expires_at);
        }
        self.post(&format!("api/v1/admin/federation/requests/{id}/accept"), body).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_request_accept(
        &self,
        id: i64,
        vpaths: &[String],
        limits: &FederationLimits,
        expires_at: Option<&str>,
        accept_their_offer: bool,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_request_accept_async(id, vpaths, limits, expires_at, accept_their_offer))
    }

    /// Decline an inbound request; the server ignores that peer's asks
    /// for seven days.
    pub async fn admin_federation_request_reject_async(
        &self,
        id: i64,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(&format!("api/v1/admin/federation/requests/{id}/reject"), serde_json::json!({})).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_request_reject(&self, id: i64) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_request_reject_async(id))
    }

    /// Withdraw an outbound request that has not been answered.
    pub async fn admin_federation_request_cancel_async(
        &self,
        id: i64,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(&format!("api/v1/admin/federation/requests/{id}/cancel"), serde_json::json!({})).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_request_cancel(&self, id: i64) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_request_cancel_async(id))
    }

    /// Drop a finished record (409 while the exchange is still live).
    pub async fn admin_federation_request_dismiss_async(
        &self,
        id: i64,
    ) -> Result<serde_json::Value, ApiError> {
        self.send(Method::DELETE, &format!("api/v1/admin/federation/requests/{id}"), None).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_request_dismiss(&self, id: i64) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_request_dismiss_async(id))
    }

    /// The inbox switch, live.
    pub async fn admin_federation_accept_requests_async(
        &self,
        enabled: bool,
    ) -> Result<serde_json::Value, ApiError> {
        self.post("api/v1/admin/federation/accept-requests", serde_json::json!({ "enabled": enabled }))
            .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_accept_requests(
        &self,
        enabled: bool,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_accept_requests_async(enabled))
    }

    /// The servers this one can read.
    pub async fn admin_federation_peers_async(&self) -> Result<Vec<FederationPeer>, ApiError> {
        self.get("api/v1/admin/federation/peers").await
    }

    /// Add a peer from a friend's `mstrfed1:` ticket; the server tests it
    /// in the background. 400 for a ticket that does not parse or one
    /// already added.
    pub async fn admin_federation_peer_add_async(
        &self,
        ticket: &str,
        name: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        let mut body = serde_json::json!({ "ticket": ticket });
        if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
            body["name"] = serde_json::json!(name);
        }
        self.post("api/v1/admin/federation/peers", body).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_peer_add(
        &self,
        ticket: &str,
        name: Option<&str>,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_peer_add_async(ticket, name))
    }

    /// Test a peer now — the server dials it and waits for its health
    /// answer, so this gets the decode ceiling.
    pub async fn admin_federation_peer_test_async(&self, id: i64) -> Result<PeerTest, ApiError> {
        let path = format!("api/v1/admin/federation/peers/{id}/test");
        #[cfg(not(target_arch = "wasm32"))]
        return self
            .send_within(Method::POST, &path, Some(serde_json::json!({})), Some(DECODE_TIMEOUT))
            .await;
        #[cfg(target_arch = "wasm32")]
        return self.post(&path, serde_json::json!({})).await;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_peer_test(&self, id: i64) -> Result<PeerTest, ApiError> {
        wait(self.admin_federation_peer_test_async(id))
    }

    /// Whether the Discover panel may query this peer.
    pub async fn admin_federation_peer_discovery_async(
        &self,
        id: i64,
        enabled: bool,
    ) -> Result<serde_json::Value, ApiError> {
        self.post(
            &format!("api/v1/admin/federation/peers/{id}/discovery"),
            serde_json::json!({ "enabled": enabled }),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_peer_discovery(
        &self,
        id: i64,
        enabled: bool,
    ) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_peer_discovery_async(id, enabled))
    }

    /// Forget a peer; its bridge is closed with it.
    pub async fn admin_federation_peer_remove_async(
        &self,
        id: i64,
    ) -> Result<serde_json::Value, ApiError> {
        self.send(Method::DELETE, &format!("api/v1/admin/federation/peers/{id}"), None).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_federation_peer_remove(&self, id: i64) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_federation_peer_remove_async(id))
    }

    // ── Backups: the admin's destinations, their runs, the live status ─────

    pub async fn admin_backup_destinations_async(&self) -> Result<Vec<BackupDestination>, ApiError> {
        let list: BackupDestinations = self.get("api/v1/admin/backup/destinations").await?;
        Ok(list.destinations)
    }

    pub async fn admin_backup_status_async(&self) -> Result<BackupStatus, ApiError> {
        self.get("api/v1/admin/backup/status").await
    }

    /// The server's platform, home and default exclude patterns.
    pub async fn admin_backup_platform_async(&self) -> Result<BackupPlatform, ApiError> {
        self.get("api/v1/admin/backup/platform").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_backup_platform(&self) -> Result<BackupPlatform, ApiError> {
        wait(self.admin_backup_platform_async())
    }

    /// Preview what saving this path would say: the hard errors and the
    /// warnings (same drive, exists with files, will be created…).
    /// `exclude_dest_id` lets an edit skip its own row in the overlap check.
    pub async fn admin_backup_check_path_async(
        &self,
        library_id: i64,
        dest_path: &str,
        exclude_dest_id: Option<i64>,
    ) -> Result<PathCheck, ApiError> {
        let mut body = serde_json::json!({ "libraryId": library_id, "destPath": dest_path });
        if let Some(id) = exclude_dest_id {
            body["excludeDestId"] = serde_json::json!(id);
        }
        self.post("api/v1/admin/backup/check-path", body).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_backup_check_path(
        &self,
        library_id: i64,
        dest_path: &str,
        exclude_dest_id: Option<i64>,
    ) -> Result<PathCheck, ApiError> {
        wait(self.admin_backup_check_path_async(library_id, dest_path, exclude_dest_id))
    }

    pub async fn admin_backup_add_async(
        &self,
        dest: &NewBackupDestination,
    ) -> Result<serde_json::Value, ApiError> {
        let mut body = serde_json::json!({
            "libraryId": dest.library_id,
            "destPath": dest.dest_path,
            "triggerType": dest.trigger_type,
            "retentionDays": dest.retention_days,
            "enabled": true,
            "interFileDelayMs": dest.inter_file_delay_ms,
        });
        if let Some(hour) = dest.daily_at_hour {
            body["dailyAtHour"] = serde_json::json!(hour);
        }
        if let Some(globs) = &dest.exclude_globs {
            body["excludeGlobs"] = serde_json::json!(globs);
        }
        self.post("api/v1/admin/backup/destinations", body).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_backup_add(&self, dest: &NewBackupDestination) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_backup_add_async(dest))
    }

    /// Change any field but the library; a queued run picks the new
    /// settings up when its turn comes, a running one finishes with the old.
    pub async fn admin_backup_patch_async(
        &self,
        id: i64,
        patch: &BackupPatch,
    ) -> Result<serde_json::Value, ApiError> {
        self.send(Method::PATCH, &format!("api/v1/admin/backup/destinations/{id}"), Some(patch.body()))
            .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_backup_patch(&self, id: i64, patch: &BackupPatch) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_backup_patch_async(id, patch))
    }

    /// Drop the schedule and its history; the files on disk stay.
    pub async fn admin_backup_remove_async(&self, id: i64) -> Result<serde_json::Value, ApiError> {
        self.send(Method::DELETE, &format!("api/v1/admin/backup/destinations/{id}"), None).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_backup_remove(&self, id: i64) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_backup_remove_async(id))
    }

    /// Run now — `queued`, or `skipped` while a run is still in progress.
    /// A disabled destination answers 400.
    pub async fn admin_backup_run_async(&self, id: i64) -> Result<RunAnswer, ApiError> {
        self.post(&format!("api/v1/admin/backup/destinations/{id}/run"), serde_json::json!({})).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_backup_run(&self, id: i64) -> Result<RunAnswer, ApiError> {
        wait(self.admin_backup_run_async(id))
    }

    /// The most recent runs, newest first.
    pub async fn admin_backup_history_async(&self, id: i64, limit: u32) -> Result<Vec<BackupRun>, ApiError> {
        let h: BackupHistory =
            self.get(&format!("api/v1/admin/backup/destinations/{id}/history?limit={limit}")).await?;
        Ok(h.history)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_backup_history(&self, id: i64, limit: u32) -> Result<Vec<BackupRun>, ApiError> {
        wait(self.admin_backup_history_async(id, limit))
    }

    // ── Torrents (admin) ────────────────────────────────────────────────────

    /// The chosen client, the access policy, every client's saved fields.
    pub async fn admin_torrent_params_async(&self) -> Result<TorrentParams, ApiError> {
        self.get("api/v1/admin/torrent").await
    }

    /// Choose the client: `disabled`, `transmission`, `qbittorrent`, `deluge`.
    /// Every client keeps its saved credentials across a switch.
    pub async fn admin_torrent_set_client_async(&self, client: &str) -> Result<serde_json::Value, ApiError> {
        self.post("api/v1/admin/torrent/client", serde_json::json!({ "client": client })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_set_client(&self, client: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_torrent_set_client_async(client))
    }

    /// Who may add torrents: `all` or `whitelist`.
    pub async fn admin_torrent_set_policy_async(&self, enabled_for: &str) -> Result<serde_json::Value, ApiError> {
        self.post("api/v1/admin/torrent/enabled-for", serde_json::json!({ "enabledFor": enabled_for })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_set_policy(&self, enabled_for: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_torrent_set_policy_async(enabled_for))
    }

    /// One user's place on the whitelist.
    pub async fn admin_user_torrent_access_async(&self, username: &str, allow: bool) -> Result<serde_json::Value, ApiError> {
        self.post(
            "api/v1/admin/users/torrent-access",
            serde_json::json!({ "username": username, "allowTorrent": allow }),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_user_torrent_access(&self, username: &str, allow: bool) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_user_torrent_access_async(username, allow))
    }

    /// Probe a daemon with the given credentials: `connect` false saves
    /// nothing, true saves them after a good probe. Always HTTP 200 — read
    /// [`ProbeAnswer::ok`].
    pub async fn admin_torrent_probe_async(
        &self,
        client: &str,
        creds: &TorrentCreds,
        connect: bool,
    ) -> Result<ProbeAnswer, ApiError> {
        let verb = if connect { "connect" } else { "test" };
        self.send_within(Method::POST, &format!("api/v1/admin/torrent/{client}/{verb}"), Some(creds.body()), daemon_ceiling())
            .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_probe(&self, client: &str, creds: &TorrentCreds, connect: bool) -> Result<ProbeAnswer, ApiError> {
        wait(self.admin_torrent_probe_async(client, creds, connect))
    }

    /// Forget a client's credentials; the daemon keeps everything.
    pub async fn admin_torrent_disconnect_async(&self, client: &str) -> Result<serde_json::Value, ApiError> {
        self.post(&format!("api/v1/admin/torrent/{client}/disconnect"), serde_json::json!({})).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_disconnect(&self, client: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_torrent_disconnect_async(client))
    }

    /// A live probe of the saved credentials.
    pub async fn admin_torrent_status_async(&self) -> Result<TorrentStatus, ApiError> {
        self.send_within(Method::GET, "api/v1/admin/torrent/status", None, daemon_ceiling()).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_status(&self) -> Result<TorrentStatus, ApiError> {
        wait(self.admin_torrent_status_async())
    }

    /// Everything the daemon knows, mStream's rows marked.
    pub async fn admin_torrent_list_async(&self) -> Result<TorrentList, ApiError> {
        self.send_within(Method::GET, "api/v1/admin/torrent/list", None, daemon_ceiling()).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_list(&self) -> Result<TorrentList, ApiError> {
        wait(self.admin_torrent_list_async())
    }

    /// Drop an mStream-added torrent from the daemon, files kept. A 404 is
    /// the server refusing a torrent mStream did not add.
    pub async fn admin_torrent_remove_async(&self, info_hash: &str) -> Result<RemoveAnswer, ApiError> {
        self.send(Method::DELETE, &format!("api/v1/admin/torrent/{info_hash}"), None).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_remove(&self, info_hash: &str) -> Result<RemoveAnswer, ApiError> {
        wait(self.admin_torrent_remove_async(info_hash))
    }

    /// The cached daemon-side view of every library.
    pub async fn admin_torrent_vpath_access_async(&self) -> Result<VpathAccess, ApiError> {
        self.get("api/v1/admin/torrent/vpath-access").await
    }

    /// Re-run the probe for one library, or every library when `None`.
    pub async fn admin_torrent_auto_detect_async(&self, vpath: Option<&str>) -> Result<VpathAccess, ApiError> {
        let body = match vpath {
            Some(v) => serde_json::json!({ "vpathName": v }),
            None => serde_json::json!({}),
        };
        self.send_within(Method::POST, "api/v1/admin/torrent/vpath-access/auto-detect", Some(body), daemon_ceiling())
            .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_auto_detect(&self, vpath: Option<&str>) -> Result<VpathAccess, ApiError> {
        wait(self.admin_torrent_auto_detect_async(vpath))
    }

    /// Type the daemon's path for a library; the server verifies it with the
    /// same probe. A 422 carries the daemon's reason.
    pub async fn admin_torrent_manual_mapping_async(&self, vpath: &str, daemon_path: &str) -> Result<serde_json::Value, ApiError> {
        self.send_within(
            Method::POST,
            "api/v1/admin/torrent/vpath-access/manual",
            Some(serde_json::json!({ "vpathName": vpath, "daemonPath": daemon_path })),
            daemon_ceiling(),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_manual_mapping(&self, vpath: &str, daemon_path: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_torrent_manual_mapping_async(vpath, daemon_path))
    }

    /// Every library's template plus the server's variables and sample.
    pub async fn admin_torrent_path_templates_async(&self) -> Result<PathTemplates, ApiError> {
        self.get("api/v1/admin/torrent/path-templates").await
    }

    /// Save a library's template; `None` clears it (freeform entry again).
    pub async fn admin_torrent_set_template_async(&self, vpath: &str, template: Option<&str>) -> Result<TemplateSaved, ApiError> {
        self.send(
            Method::PUT,
            &format!("api/v1/admin/torrent/path-templates/{vpath}"),
            Some(serde_json::json!({ "template": template })),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_set_template(&self, vpath: &str, template: Option<&str>) -> Result<TemplateSaved, ApiError> {
        wait(self.admin_torrent_set_template_async(vpath, template))
    }

    /// Hand the server a `.torrent` for content already on disk: multipart,
    /// one file, the libraries to search (none = every library). Always HTTP
    /// 200 — the outcome is in the body. The server hashes the files before
    /// it answers, so the call gets the torrent routes' own ceiling.
    pub async fn admin_torrent_seed_existing_async(
        &self,
        file_name: &str,
        bytes: &[u8],
        vpaths: &[String],
    ) -> Result<SeedOutcome, ApiError> {
        let mut form = Multipart::new();
        if !vpaths.is_empty() {
            form.field("vpaths", &serde_json::to_string(vpaths).unwrap_or_default());
        }
        form.file("torrentFile", file_name, bytes);
        self.post_multipart("api/v1/admin/torrent/seed-existing", form, Some(DETECT_TIMEOUT)).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_torrent_seed_existing(&self, file_name: &str, bytes: &[u8], vpaths: &[String]) -> Result<SeedOutcome, ApiError> {
        wait(self.admin_torrent_seed_existing_async(file_name, bytes, vpaths))
    }

    /// Every user with their flags, keyed by username.
    pub async fn admin_users_async(&self) -> Result<std::collections::BTreeMap<String, AdminUser>, ApiError> {
        self.get("api/v1/admin/users").await
    }

    /// Create a user: `PUT /admin/users`. The server refuses a taken name
    /// with a bare 500, so callers check the list first.
    pub async fn admin_add_user_async(&self, user: &NewUser) -> Result<serde_json::Value, ApiError> {
        self.send(Method::PUT, "api/v1/admin/users", Some(user.body())).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_add_user(&self, user: &NewUser) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_add_user_async(user))
    }

    /// Delete a user: `DELETE /admin/users {username}`. The server cascades
    /// the user's playlists, play history and library grants; files stay.
    pub async fn admin_delete_user_async(&self, username: &str) -> Result<serde_json::Value, ApiError> {
        self.send(Method::DELETE, "api/v1/admin/users", Some(serde_json::json!({ "username": username }))).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_delete_user(&self, username: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_delete_user_async(username))
    }

    /// Set a user's password: `POST /admin/users/password`.
    pub async fn admin_set_user_password_async(&self, username: &str, password: &str) -> Result<serde_json::Value, ApiError> {
        self.post("api/v1/admin/users/password", serde_json::json!({ "username": username, "password": password })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_set_user_password(&self, username: &str, password: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_set_user_password_async(username, password))
    }

    /// Replace a user's library grant: `POST /admin/users/vpaths` with the
    /// whole list.
    pub async fn admin_set_user_vpaths_async(&self, username: &str, vpaths: &[String]) -> Result<serde_json::Value, ApiError> {
        self.post("api/v1/admin/users/vpaths", serde_json::json!({ "username": username, "vpaths": vpaths })).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_set_user_vpaths(&self, username: &str, vpaths: &[String]) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_set_user_vpaths_async(username, vpaths))
    }

    /// Set a user's five access flags as one: `POST /admin/users/access`.
    /// The route defaults any flag it does not see (file changes on,
    /// server audio off), so a caller changing one flag echoes them all.
    pub async fn admin_set_user_access_async(&self, username: &str, access: &UserAccess) -> Result<serde_json::Value, ApiError> {
        self.post("api/v1/admin/users/access", access.body(username)).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn admin_set_user_access(&self, username: &str, access: &UserAccess) -> Result<serde_json::Value, ApiError> {
        wait(self.admin_set_user_access_async(username, access))
    }

    // ── Stats API v2 (/api/v1/stats/*) — the read side, for `stats` ──
    // Every read is scoped to the signed-in account (401 on a server with
    // no accounts). `tz` is an IANA zone for the period and day boundaries;
    // `origin` is all / local / peers; a period is `kind` + `offset` back
    // from the current one, or `all`.

    fn stats_range(&self, path: &str, period: &str, offset: i32, tz: &str, origin: Option<&str>) -> String {
        let tz = urlencode(tz);
        let mut q = format!("{path}?period={period}&offset={offset}&tz={tz}");
        if let Some(origin) = origin {
            q.push_str(&format!("&origin={origin}"));
        }
        q
    }

    pub async fn stats_summary_async(&self, period: &str, offset: i32, tz: &str, origin: &str) -> Result<StatsSummary, ApiError> {
        self.get(&self.stats_range("api/v1/stats/summary", period, offset, tz, Some(origin))).await
    }

    /// Plays per bucket. Profile buckets (`hourOfDay`, `weekday`) are not
    /// narrowed by origin, so this sends none.
    pub async fn stats_timeseries_async(&self, bucket: &str, period: &str, offset: i32, tz: &str, origin: &str) -> Result<StatsTimeseries, ApiError> {
        let path = self.stats_range("api/v1/stats/timeseries", period, offset, tz, Some(origin));
        self.get(&format!("{path}&bucket={bucket}")).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn stats_top_async(&self, entity: &str, metric: &str, period: &str, offset: i32, tz: &str, origin: &str, limit: u32) -> Result<StatsTop, ApiError> {
        let path = self.stats_range("api/v1/stats/top", period, offset, tz, Some(origin));
        self.get(&format!("{path}&entity={entity}&metric={metric}&limit={limit}")).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_arguments)]
    pub fn stats_top(&self, entity: &str, metric: &str, period: &str, offset: i32, tz: &str, origin: &str, limit: u32) -> Result<StatsTop, ApiError> {
        wait(self.stats_top_async(entity, metric, period, offset, tz, origin, limit))
    }

    /// A page of the log. `before` is the previous page's `next` cursor.
    pub async fn stats_history_async(&self, period: &str, offset: i32, tz: &str, origin: &str, before: Option<&str>, limit: u32) -> Result<StatsHistory, ApiError> {
        let mut path = self.stats_range("api/v1/stats/history", period, offset, tz, Some(origin));
        path.push_str(&format!("&limit={limit}"));
        if let Some(cursor) = before {
            path.push_str(&format!("&before={}", urlencode(cursor)));
        }
        self.get(&path).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn stats_history(&self, period: &str, offset: i32, tz: &str, origin: &str, before: Option<&str>, limit: u32) -> Result<StatsHistory, ApiError> {
        wait(self.stats_history_async(period, offset, tz, origin, before, limit))
    }

    pub async fn stats_periods_async(&self, tz: &str) -> Result<StatsPeriods, ApiError> {
        self.get(&format!("api/v1/stats/periods?tz={}", urlencode(tz))).await
    }

    /// Forget one play: `DELETE /stats/plays/:id`. Its counters and its hour
    /// in the rollup are decremented; a 404 means it was already gone.
    pub async fn stats_forget_async(&self, id: &str) -> Result<serde_json::Value, ApiError> {
        self.send(Method::DELETE, &format!("api/v1/stats/plays/{}", urlencode(id)), None).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn stats_forget(&self, id: &str) -> Result<serde_json::Value, ApiError> {
        wait(self.stats_forget_async(id))
    }

    /// Per-library scan progress (works for any signed-in user; on a fresh
    /// zero-account server too).
    pub async fn scan_progress_async(&self) -> Result<Vec<ScanProgressRow>, ApiError> {
        self.get("api/v1/scan/progress").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn scan_progress(&self) -> Result<Vec<ScanProgressRow>, ApiError> {
        wait(self.scan_progress_async())
    }

    /// The enrichment passes' live state — what runs AFTER the file
    /// scan. Same auth tier as scan_progress.
    pub async fn scan_status_async(&self) -> Result<crate::api::types::ScanStatus, ApiError> {
        self.get("api/v1/scan/status").await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn scan_status(&self) -> Result<crate::api::types::ScanStatus, ApiError> {
        wait(self.scan_status_async())
    }

}

/// A `multipart/form-data` body, assembled by hand: the torrent routes
/// are the API's only multipart, and reqwest's feature for it would pull
/// a MIME-guessing dependency in for one boundary string. Same encoding
/// on both builds.
pub(crate) struct Multipart {
    boundary: String,
    body: Vec<u8>,
}

impl Multipart {
    pub(crate) fn new() -> Self {
        Multipart {
            boundary: format!("----mstream-player-{:016x}{:016x}", fastrand::u64(..), fastrand::u64(..)),
            body: Vec::new(),
        }
    }

    /// A header parameter value: quotes and line breaks would end the
    /// part early, so they are replaced rather than escaped (the server
    /// only ever shows the filename back).
    fn param(value: &str) -> String {
        value.chars().map(|c| if c == '"' || c == '\r' || c == '\n' { '_' } else { c }).collect()
    }

    pub(crate) fn field(&mut self, name: &str, value: &str) -> &mut Self {
        self.body.extend(format!(
            "--{}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n",
            self.boundary,
            Self::param(name)
        ).into_bytes());
        self.body.extend(value.as_bytes());
        self.body.extend(b"\r\n");
        self
    }

    pub(crate) fn file(&mut self, name: &str, filename: &str, bytes: &[u8]) -> &mut Self {
        self.body.extend(format!(
            "--{}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: application/x-bittorrent\r\n\r\n",
            self.boundary,
            Self::param(name),
            Self::param(filename)
        ).into_bytes());
        self.body.extend(bytes);
        self.body.extend(b"\r\n");
        self
    }

    /// The `Content-Type` header value and the finished body.
    pub(crate) fn finish(mut self) -> (String, Vec<u8>) {
        self.body.extend(format!("--{}--\r\n", self.boundary).into_bytes());
        (format!("multipart/form-data; boundary={}", self.boundary), self.body)
    }
}

/// Send a built request and read its answer whole: the status and the
/// body as text.
async fn read_answer(req: reqwest::RequestBuilder) -> Result<(StatusCode, String), ApiError> {
    let resp = req.send().await.map_err(unreached)?;
    let status = resp.status();
    let text = resp.text().await.map_err(unreached)?;
    Ok((status, text))
}

/// A request that got no answer, in words without its URL: a tunnel's
/// carries its loopback token (`__lt`), and the words reach reports.
fn unreached(e: reqwest::Error) -> ApiError {
    ApiError::Network(e.without_url().to_string())
}

/// An answer mapped: a refusal as [`refused`] words it, else the body read
/// as `T`.
fn answer_of<T: DeserializeOwned>(status: StatusCode, text: &str, path: &str, words_on_404: bool) -> Result<T, ApiError> {
    if let Some(refusal) = refused(status, text, path, words_on_404) {
        return Err(refusal);
    }

    serde_json::from_str(text).map_err(|e| ApiError::Decode {
        endpoint: path.to_string(),
        message: e.to_string(),
    })
}

/// What a status that is not a 2xx means: only 401 is a session problem,
/// the other failures carry the server's words as [`extract_error`] reads
/// them out of the body — a 404's too on the plug-in routes
/// (`words_on_404`), where any other call's names its path. `None` for a
/// success. The card transfer's calls, which read their answers
/// themselves, map them through it too.
fn refused(status: StatusCode, body: &str, path: &str, words_on_404: bool) -> Option<ApiError> {
    match status {
        StatusCode::UNAUTHORIZED => Some(ApiError::Unauthorized),
        StatusCode::FORBIDDEN => Some(ApiError::Forbidden(extract_error(body))),
        StatusCode::NOT_FOUND if words_on_404 => Some(ApiError::NotFound(extract_error(body))),
        StatusCode::NOT_FOUND => Some(ApiError::NotFound(path.to_string())),
        s if !s.is_success() => Some(ApiError::Server { status: s.as_u16(), message: extract_error(body) }),
        _ => None,
    }
}

/// A start's 409 that says the destination it showed is no longer the one
/// in force (`{error: "destination_changed", destination}`): the one that
/// is — only an explicit `null` is nowhere; no `destination` key, or one
/// this client cannot read, names none (the webapp's `'destination' in
/// body`): what is drawn stays, and the view is read again. Any other 409
/// is no such answer.
fn destination_changed(text: &str) -> Option<JobStartAnswer> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    if v.get("error").and_then(serde_json::Value::as_str) != Some("destination_changed") {
        return None;
    }
    let now = match v.get("destination") {
        Some(serde_json::Value::Null) => Some(None),
        Some(d) => serde_json::from_value(d.clone()).ok().map(Some),
        None => None,
    };
    Some(JobStartAnswer::DestinationChanged(now))
}

/// A server from before the start's `destination` (mStream before
/// 2026-10-21, its jobs route's body strict): Joi's 400 for the key.
fn destination_unknown(status: StatusCode, text: &str) -> bool {
    status == StatusCode::BAD_REQUEST && extract_error(text).contains("\"destination\" is not allowed")
}

/// Pull mStream's `{"error": "..."}` out of a failure body, falling back to a
/// trimmed excerpt of whatever was actually returned. The torrent routes'
/// shape — `{ ok: false, error: <code>, message: <words> }` — reads as the
/// sentence, never the code.
fn extract_error(body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        // Newer routes answer `{error: <code>, message: <sentence>}`; the
        // sentence is the one for a human.
        let message = v.get("message").and_then(|m| m.as_str()).filter(|m| !m.trim().is_empty());
        let error = v.get("error").and_then(|e| e.as_str());
        if let Some(text) = message.or(error) {
            return text.to_string();
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return "(empty response)".to_string();
    }
    trimmed.chars().take(200).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_peer_client_rewrites_every_path_onto_the_parents_proxies() {
        // Contract clause 27: reads through the browse proxy, art through
        // the art proxy; the parent's base and token throughout.
        let client = Client::new("http://parent:3000/").unwrap().with_token(Some("pt".into())).with_peer(Some(3));
        assert_eq!(
            client.endpoint("api/v1/db/albums").unwrap().as_str(),
            "http://parent:3000/api/v1/federation/peers/3/api/api/v1/db/albums"
        );
        assert_eq!(
            client.endpoint("album-art/cover.jpeg").unwrap().as_str(),
            "http://parent:3000/api/v1/federation/peers/3/art/cover.jpeg"
        );
        assert_eq!(client.server(), "http://parent:3000", "the base is the parent's");
        assert_eq!(client.peer(), Some(3));
        let plain = Client::new("http://parent:3000").unwrap();
        assert_eq!(plain.endpoint("api/v1/db/albums").unwrap().as_str(), "http://parent:3000/api/v1/db/albums");
    }

    #[test]
    fn a_multipart_body_carries_fields_and_the_file_between_its_boundary() {
        let mut form = Multipart::new();
        form.field("vpath", "music").field("renameRoot", "true");
        form.file("torrentFile", "vela \"deluxe\".torrent", b"d4:infod4:name4:Velaee");
        let (content_type, body) = form.finish();
        let boundary = content_type.strip_prefix("multipart/form-data; boundary=").unwrap().to_string();
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"vpath\"\r\n\r\nmusic\r\n")));
        assert!(text.contains("name=\"renameRoot\"\r\n\r\ntrue\r\n"));
        assert!(
            text.contains("name=\"torrentFile\"; filename=\"vela _deluxe_.torrent\"\r\nContent-Type: application/x-bittorrent\r\n\r\nd4:infod4:name4:Velaee\r\n"),
            "quotes in a filename cannot end the part early: {text}"
        );
        assert!(text.ends_with(&format!("--{boundary}--\r\n")));
        assert_eq!(text.matches(&format!("--{boundary}")).count(), 4, "three parts and the close");
    }

    #[test]
    fn the_flags_that_exist_to_route_round_the_config_do_not_need_it() {
        let scratch = crate::config::testing::Scratch::new("resolve-explicit");
        std::fs::write(scratch.dir.join("config.toml"), "this is not toml [[[").unwrap();

        // Both answers given: nothing about this command needs the file, so
        // its state should not decide whether the command runs.
        let Ok(client) = Client::resolve(Some("http://host:3000"), Some("t")) else {
            panic!("--server and --token should not consult the config");
        };
        assert_eq!(client.server(), "http://host:3000");
        assert_eq!(client.token(), Some("t"));

        // A missing answer still reads it, and still reports it plainly.
        let Err(err) = Client::resolve(None, None) else {
            panic!("a config this broken cannot name a server");
        };
        assert!(err.to_string().contains("is not valid"), "got: {err}");
    }

    /// Its identity was asked as an address once a connected server had been
    /// browsed last, and every command without `--server` failed on it.
    #[test]
    fn a_command_says_why_it_cannot_ask_a_connected_server() {
        let _scratch = crate::config::testing::Scratch::new("resolve-peer");
        let attic = "http://attic:3000";
        let peer = crate::config::PeerEntry { parent: attic.into(), id: 3, name: "Nas".into(), missing: false, hidden: false };
        let nas = crate::config::ServerEntry { url: crate::config::peer_identity(attic, 3), peer: Some(peer), ..Default::default() };
        let mut config = crate::config::Config { servers: vec![nas], ..Default::default() };
        crate::config::save(&config).unwrap();
        let Err(err) = Client::resolve(None, None) else { panic!("no address to ask") };
        assert!(err.to_string().contains("--server") && !err.to_string().contains("mstream+peer"), "{err}");
        // Its parent is asked where the user hides it: that is a server.
        config.servers.push(crate::config::ServerEntry { url: attic.into(), ..Default::default() });
        config.servers[0].peer.as_mut().unwrap().hidden = true;
        crate::config::save(&config).unwrap();
        assert_eq!(Client::resolve(None, None).map(|client| client.server()).ok().as_deref(), Some(attic));
    }

    #[test]
    fn normalizes_base_url_for_subpaths() {
        let c = Client::new("http://host:3000").unwrap();
        assert_eq!(c.endpoint("api/v1/ping").unwrap().as_str(), "http://host:3000/api/v1/ping");

        // A reverse-proxied server under a subpath must keep the prefix.
        let c = Client::new("http://host/mstream").unwrap();
        assert_eq!(c.endpoint("api/v1/ping").unwrap().as_str(), "http://host/mstream/api/v1/ping");

        let c = Client::new("http://host/mstream/").unwrap();
        assert_eq!(c.endpoint("api/v1/ping").unwrap().as_str(), "http://host/mstream/api/v1/ping");
    }

    #[test]
    fn server_strips_trailing_slash_for_stream_urls() {
        let c = Client::new("http://host:3000").unwrap();
        assert_eq!(c.server(), "http://host:3000");
        assert_eq!(
            c.with_token(Some("t".into())).media_url("lib/a.mp3").unwrap(),
            "http://host:3000/media/lib/a.mp3?token=t"
        );
    }

    #[test]
    fn rejects_non_http_schemes() {
        assert!(Client::new("ftp://host").is_err());
        assert!(Client::new("not a url").is_err());
    }

    #[test]
    fn server_info_reads_the_version_and_tolerates_its_absence() {
        // `GET /api/` — "server" is the mStream version; a future shape
        // that drops or adds fields must not break the read.
        let info: ServerInfo = serde_json::from_str(
            r#"{"server":"5.13.2","apiVersions":["1"],"features":{"subsonic":false}}"#,
        )
        .unwrap();
        assert_eq!(info.version.as_deref(), Some("5.13.2"));
        assert_eq!(info.api_versions, vec!["1"]);

        let bare: ServerInfo = serde_json::from_str("{}").unwrap();
        assert_eq!(bare.version, None);
    }

    #[test]
    fn a_self_signed_client_still_builds_on_the_verified_path() {
        // The flag only loosens TLS verification; everything else about the
        // client — base URL handling above all — is the same construction.
        let c = Client::new_with("https://attic.local:3000", true).unwrap();
        assert_eq!(c.server(), "https://attic.local:3000");
        assert!(Client::new_with("not a url", true).is_err());
    }

    #[test]
    fn flags_plaintext_remote_servers_only() {
        assert!(Client::new("http://music.example.com").unwrap().is_insecure_remote());
        assert!(!Client::new("https://music.example.com").unwrap().is_insecure_remote());
        assert!(!Client::new("http://localhost:3000").unwrap().is_insecure_remote());
        assert!(!Client::new("http://127.0.0.1:3000").unwrap().is_insecure_remote());
        // A LAN server over http is the normal mStream deployment, not a
        // finding — see server_url::crosses_the_internet_unencrypted.
        assert!(!Client::new("http://192.168.1.71:3999").unwrap().is_insecure_remote());
    }

    #[test]
    fn extracts_server_error_messages() {
        assert_eq!(extract_error(r#"{"error":"Playlist not found"}"#), "Playlist not found");
        assert_eq!(extract_error("boom"), "boom");
        assert_eq!(extract_error("   "), "(empty response)");
        // The torrent routes carry a code under `error` and the sentence
        // under `message`: the sentence is the one for a human.
        assert_eq!(
            extract_error(r#"{"ok":false,"error":"no_source","message":"Provide a .torrent file"}"#),
            "Provide a .torrent file"
        );
    }

    /// The two halves of one rule (performance audit #98): the API client
    /// offers gzip and reads a gzipped answer as if it were plain, and a
    /// stream open offers nothing, so the length it hands back for seeking
    /// is the length the server sent. The stream half lives here because
    /// the contrast is the point.
    #[test]
    fn json_may_arrive_gzipped_and_audio_never_does() {
        use std::io::{Read, Write};
        use std::sync::{Arc, Mutex};

        // gzip.compress(b'{"vpaths":["zipped"]}', mtime=0), from Python.
        const ZIPPED_PING: [u8; 41] = [
            0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xab, 0x56, 0x2a, 0x2b,
            0x48, 0x2c, 0xc9, 0x28, 0x56, 0xb2, 0x8a, 0x56, 0xaa, 0xca, 0x2c, 0x28, 0x48, 0x4d,
            0x51, 0x8a, 0xad, 0x05, 0x00, 0x00, 0xf2, 0x56, 0xa0, 0x15, 0x00, 0x00, 0x00,
        ];
        // What each request asked for, and a server that answers the way
        // mStream's compression does: gzip only when it was offered.
        let heads = Arc::new(Mutex::new(Vec::<String>::new()));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = heads.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
                let offered = head.lines().any(|l| l.starts_with("accept-encoding:") && l.contains("gzip"));
                let reply = if head.starts_with("get /api/v1/ping") && offered {
                    let mut reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                         Content-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
                        ZIPPED_PING.len()
                    )
                    .into_bytes();
                    reply.extend_from_slice(&ZIPPED_PING);
                    reply
                } else {
                    b"HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: 4\r\n\r\nRIFF".to_vec()
                };
                seen.lock().unwrap().push(head);
                let _ = stream.write_all(&reply);
            }
        });

        let ping = Client::new(&format!("http://{addr}")).unwrap().ping().unwrap();
        assert_eq!(ping.vpaths, vec!["zipped"], "the gzipped answer read as plain JSON");

        let (_reader, length) = crate::engine::http::open(&format!("http://{addr}/media/a.wav")).unwrap();
        assert_eq!(length, Some(4), "the stream kept its Content-Length");

        let heads = heads.lock().unwrap();
        let asked = |path: &str| heads.iter().find(|h| h.contains(path)).cloned().unwrap_or_default();
        assert!(asked("/api/v1/ping").contains("accept-encoding: gzip"), "{heads:?}");
        assert!(!asked("/media/a.wav").contains("accept-encoding"), "{heads:?}");
    }

    /// A server on a loopback port that answers each of `replies` to one
    /// connection in turn, and hands back every request's head.
    fn canned_server(replies: Vec<Vec<u8>>) -> (u16, std::sync::mpsc::Receiver<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let (seen_tx, seen_rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for reply in replies {
                let Ok((mut sock, _)) = listener.accept() else { return };
                let mut head = Vec::new();
                let mut byte = [0u8; 512];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut byte) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&byte[..n]),
                    }
                }
                let _ = seen_tx.send(String::from_utf8_lossy(&head).to_string());
                let _ = sock.write_all(&reply);
            }
        });
        (port, seen_rx)
    }

    pub(crate) fn reply(status: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn the_logs_download_keeps_the_body_as_bytes_and_maps_refusals() {
        // Not UTF-8 anywhere: read as text, it would come back changed.
        let zip: Vec<u8> = vec![b'P', b'K', 3, 4, 0xff, 0xfe, 0x00, 0x80, 0xc3];
        let (port, seen) = canned_server(vec![
            reply("200 OK", "application/zip", &zip),
            reply("404 Not Found", "text/html", b"<pre>Cannot GET</pre>"),
            reply("403 Forbidden", "application/json", br#"{"error":"Admin access required"}"#),
            reply("405 Method Not Allowed", "application/json", br#"{"error":"not here"}"#),
        ]);
        let client =
            Client::new(&format!("http://127.0.0.1:{port}")).unwrap().with_token(Some("tok".into()));

        assert_eq!(client.admin_logs_download().expect("the zip"), zip);
        let head = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(head.starts_with("GET /api/v1/admin/logs/download HTTP/1.1\r\n"), "{head}");
        assert!(head.to_ascii_lowercase().contains("x-access-token: tok\r\n"), "{head}");

        match client.admin_logs_download() {
            Err(ApiError::NotFound(path)) => assert_eq!(path, "api/v1/admin/logs/download"),
            other => panic!("a server without the route: {other:?}"),
        }
        match client.admin_logs_download() {
            Err(ApiError::Forbidden(words)) => assert_eq!(words, "Admin access required"),
            other => panic!("a refused download: {other:?}"),
        }
        match client.admin_logs_download() {
            Err(ApiError::Server { status, message }) => {
                assert_eq!(status, 405);
                assert_eq!(message, "not here");
            }
            other => panic!("any other refusal: {other:?}"),
        }
    }

    /// [`canned_server`], handing back every request whole — its head and
    /// its body (read to its Content-Length).
    pub(crate) fn canned_server_bodies(replies: Vec<Vec<u8>>) -> (u16, std::sync::mpsc::Receiver<(String, String)>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let (seen_tx, seen_rx) = std::sync::mpsc::channel::<(String, String)>();
        std::thread::spawn(move || {
            for reply in replies {
                let Ok((mut sock, _)) = listener.accept() else { return };
                let mut data = Vec::new();
                let mut byte = [0u8; 4096];
                let split = loop {
                    if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                    match sock.read(&mut byte) {
                        Ok(0) | Err(_) => break data.len(),
                        Ok(n) => data.extend_from_slice(&byte[..n]),
                    }
                };
                let head = String::from_utf8_lossy(&data[..split]).to_string();
                let length = head
                    .lines()
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                    .unwrap_or(0);
                while data.len() < split + length {
                    match sock.read(&mut byte) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => data.extend_from_slice(&byte[..n]),
                    }
                }
                let body = String::from_utf8_lossy(&data[split..]).to_string();
                let _ = seen_tx.send((head, body));
                let _ = sock.write_all(&reply);
            }
        });
        (port, seen_rx)
    }

    pub(crate) fn json_reply(status: &str, body: serde_json::Value) -> Vec<u8> {
        reply(status, "application/json", body.to_string().as_bytes())
    }

    pub(crate) fn seen_json(seen: &std::sync::mpsc::Receiver<(String, String)>) -> (String, serde_json::Value) {
        let (head, body) = seen.recv_timeout(Duration::from_secs(5)).expect("a request");
        let line = head.lines().next().unwrap_or_default().to_string();
        (line, if body.is_empty() { serde_json::Value::Null } else { serde_json::from_str(&body).expect("a JSON body") })
    }

    #[test]
    fn a_mood_filter_rides_in_a_post_body_and_no_filter_keeps_the_plain_get() {
        let (port, seen) = canned_server_bodies(vec![
            json_reply("200 OK", serde_json::json!({ "albums": [{ "name": "Stim Pack" }], "moods": {} })),
            json_reply("200 OK", serde_json::json!({ "artists": ["ALM"], "moods": { "energy": "relaxed" } })),
            json_reply("200 OK", serde_json::json!({ "albums": [], "moods": { "tags": ["party"] } })),
            json_reply("200 OK", serde_json::json!({ "artists": ["ALM", "Boukmanflow"] })),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let albums = wait(client.albums_async(MoodFilter::NONE)).unwrap();
        assert_eq!(albums.len(), 1);
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("GET /api/v1/db/albums "), "{line}");
        assert_eq!(body, serde_json::Value::Null, "no filter, no body");

        let relaxed = MoodFilter::NONE.press(MoodScale::Energy, "relaxed");
        assert_eq!(wait(client.artists_async(relaxed)).unwrap(), vec!["ALM".to_string()]);
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/db/artists "), "{line}");
        assert_eq!(body, serde_json::json!({ "moods": { "energy": "relaxed" } }));

        assert!(wait(client.albums_async(MoodFilter::NONE.toggle_tag("party"))).unwrap().is_empty());
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/db/albums "), "{line}");
        assert_eq!(body, serde_json::json!({ "moods": { "tags": ["party"] } }));

        // A level with no mood filters nothing: the plain GET.
        let lone = MoodFilter::NONE.with_level(MoodLevel::Strict);
        assert_eq!(wait(client.artists_async(lone)).unwrap().len(), 2);
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("GET /api/v1/db/artists "), "{line}");
        assert_eq!(body, serde_json::Value::Null, "a lone level, no body");
    }

    #[test]
    fn rated_is_a_plain_get_unfiltered_and_a_post_with_moods_filtered() {
        let song = |path: &str, at: Option<f64>| {
            let mut row = serde_json::json!({ "filepath": path, "metadata": { "title": path, "rating": 10 } });
            if let Some(at) = at {
                row["moodMatch"] = at.into();
            }
            row
        };
        let (port, seen) = canned_server_bodies(vec![
            json_reply("200 OK", serde_json::json!([song("a.mp3", None), song("b.mp3", None)])),
            json_reply("200 OK", serde_json::json!([song("b.mp3", Some(0.555))])),
            json_reply("200 OK", serde_json::json!([song("b.mp3", Some(0.51))])),
            json_reply("200 OK", serde_json::json!([song("a.mp3", None)])),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let all = wait(client.rated_async(MoodFilter::NONE)).unwrap();
        assert_eq!(all.iter().map(|s| s.track.filepath.as_str()).collect::<Vec<_>>(), vec!["a.mp3", "b.mp3"]);
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("GET /api/v1/db/rated "), "{line}");
        assert_eq!(body, serde_json::Value::Null, "no filter, no body");

        let relaxed = MoodFilter::NONE.press(MoodScale::Energy, "relaxed");
        let songs = wait(client.rated_async(relaxed)).unwrap();
        assert_eq!(songs[0].mood_match, Some(0.555));
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/db/rated "), "{line}");
        assert_eq!(body, serde_json::json!({ "moods": { "energy": "relaxed" } }));

        wait(client.rated_async(relaxed.with_level(MoodLevel::Strict))).unwrap();
        let (_, body) = seen_json(&seen);
        assert_eq!(body, serde_json::json!({ "moods": { "energy": "relaxed", "threshold": 0.7 } }), "inside moods");

        wait(client.rated_async(MoodFilter::NONE.with_level(MoodLevel::Loose))).unwrap();
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("GET /api/v1/db/rated "), "a lone level keeps the GET: {line}");
        assert_eq!(body, serde_json::Value::Null);
    }

    #[test]
    fn recent_sends_moods_beside_its_limit_with_the_threshold_inside() {
        let (port, seen) = canned_server_bodies(vec![
            json_reply("200 OK", serde_json::json!([{ "filepath": "new.mp3", "metadata": { "title": "New" } }])),
            json_reply(
                "200 OK",
                serde_json::json!([
                    { "filepath": "host.mp3", "metadata": {}, "moodMatch": 0.865 },
                    { "filepath": "civil.mp3", "metadata": {}, "moodMatch": null },
                ]),
            ),
            json_reply("200 OK", serde_json::json!([])),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let songs = wait(client.recently_added_async(100, MoodFilter::NONE)).unwrap();
        assert_eq!((songs[0].track.filepath.as_str(), songs[0].mood_match), ("new.mp3", None));
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/db/recent/added "), "{line}");
        assert_eq!(body, serde_json::json!({ "limit": 100 }));

        let loose = MoodFilter::NONE.press(MoodScale::Voice, "instrumental").with_level(MoodLevel::Loose);
        let songs = wait(client.recently_added_async(100, loose)).unwrap();
        assert_eq!(songs.iter().map(|s| s.mood_match).collect::<Vec<_>>(), vec![Some(0.865), None]);
        let (_, body) = seen_json(&seen);
        assert_eq!(
            body,
            serde_json::json!({ "limit": 100, "moods": { "voice": "instrumental", "threshold": 0.3 } })
        );

        // A lone level: the limit alone.
        wait(client.recently_added_async(100, MoodFilter::NONE.with_level(MoodLevel::Strict))).unwrap();
        let (_, body) = seen_json(&seen);
        assert_eq!(body, serde_json::json!({ "limit": 100 }));
    }

    #[test]
    fn a_copy_starts_with_the_row_unchanged_and_the_servers_refusals_keep_their_words() {
        let row = serde_json::json!({ "artist": "Boukmanflow", "title": "Late Train Verse", "album": "Borrowed Tapes",
            "filepath": "peerlib/Boukmanflow/Borrowed Tapes/02.mp3", "peer": { "id": 1, "name": "Stage Peer B" },
            "source": "federation", "albumArt": "c0ffee.jpg", "similarity": 0.9, "seedHash": null });
        let job = serde_json::json!({ "id": 7, "plugin": "federation-copy", "state": "queued", "key": "text:x", "params": null });
        let (port, seen) = canned_server_bodies(vec![
            json_reply("202 Accepted", serde_json::json!({ "created": true, "job": job })),
            json_reply("200 OK", serde_json::json!({ "created": false, "job": job })),
            json_reply("403 Forbidden", serde_json::json!({ "error": "Uploading Disabled" })),
            json_reply("409 Conflict", serde_json::json!({ "error": "someone else on this server is already getting this — try again in a moment" })),
            json_reply("429 Too Many Requests", serde_json::json!({ "error": "you have 20 jobs queued or running — wait for some to finish (the limit is 20)" })),
            json_reply("404 Not Found", serde_json::json!({ "error": "Unknown plug-in: federation-copy" })),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap().with_token(Some("tok".into()));
        let started = |r: Result<JobStartAnswer, ApiError>| match r.unwrap() {
            JobStartAnswer::Started(started) => started,
            other => panic!("{other:?}"),
        };
        let first = started(wait(client.plugin_job_start_async(COPY_PLUGIN, &row, Some(JobScope::Song), None, None)));
        assert!(first.created && first.job.id == 7);
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/discovery/plugins/federation-copy/jobs "), "{line}");
        assert_eq!(body, serde_json::json!({ "recommendation": row }), "the row exactly as it came, no scope for a song");
        let again = started(wait(client.plugin_job_start_async(COPY_PLUGIN, &row, Some(JobScope::ArtistMissing), None, None)));
        assert!(!again.created, "a live job already covers it");
        assert_eq!(seen_json(&seen).1["scope"], "artist-missing");
        let words = |r: Result<JobStartAnswer, ApiError>| PluginFailure::of(&r.unwrap_err());
        assert_eq!(words(wait(client.plugin_job_start_async(COPY_PLUGIN, &row, None, None, None))), PluginFailure::Refused { status: 403, words: "Uploading Disabled".into() });
        // Another account's live copy is a 409 of its own words, never a changed destination.
        assert_eq!(
            words(wait(client.plugin_job_start_async(COPY_PLUGIN, &row, None, None, None))).words(),
            "someone else on this server is already getting this — try again in a moment"
        );
        assert!(matches!(words(wait(client.plugin_job_start_async(COPY_PLUGIN, &row, None, None, None))), PluginFailure::Refused { status: 429, .. }));
        // A 404's words are kept on the plug-in routes (never the path).
        assert_eq!(
            words(wait(client.plugin_job_start_async(COPY_PLUGIN, &row, None, None, None))),
            PluginFailure::Refused { status: 404, words: "Unknown plug-in: federation-copy".into() }
        );
        // A server that is not there: "your server didn't answer".
        let gone = Client::new("http://127.0.0.1:9").unwrap();
        assert!(PluginFailure::of(&wait(gone.discovery_plugins_async()).unwrap_err()).unreachable());
    }

    #[test]
    fn a_start_sends_the_place_it_showed_and_a_changed_one_is_an_answer() {
        // discovery-page clauses 145–146 (mStream 95f2205a): the body
        // carries the destination LANDS IN drew — its source dropped — or
        // null; the server's 409 destination_changed names the one in force.
        let row = serde_json::json!({ "artist": "Boukmanflow", "title": "Late Train Verse", "peer": { "id": 1 } });
        let job = serde_json::json!({ "id": 8, "plugin": "federation-copy", "state": "queued",
            "params": { "destination": { "vpath": "copies", "base": "from-peers", "layout": "{{ARTIST}}/{{ALBUM}}", "source": "user" } } });
        let music = serde_json::json!({ "vpath": "music", "base": "", "layout": "{{ARTIST}}/{{YEAR}} - {{ALBUM}}", "source": "default" });
        let changed = |now: serde_json::Value| {
            json_reply("409 Conflict", serde_json::json!({ "error": "destination_changed",
                "message": "your collection destination has changed — check where this will land and ask again", "destination": now }))
        };
        let (port, seen) = canned_server_bodies(vec![
            json_reply("202 Accepted", serde_json::json!({ "created": true, "job": job })),
            changed(music.clone()),
            changed(serde_json::Value::Null),
            json_reply("409 Conflict", serde_json::json!({ "error": "someone else on this server is already getting this — try again in a moment" })),
            // No destination named, and one this client cannot read.
            json_reply("409 Conflict", serde_json::json!({ "error": "destination_changed", "message": "moved" })),
            changed(serde_json::json!("copies")),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let shown = CollectionDestination {
            vpath: "copies".into(),
            base: "from-peers".into(),
            layout: "{{ARTIST}}/{{ALBUM}}".into(),
            source: Some("user".into()),
        };
        match wait(client.plugin_job_start_async(COPY_PLUGIN, &row, Some(JobScope::Album), Some(Some(&shown)), None)).unwrap() {
            JobStartAnswer::Started(started) => {
                assert_eq!(started.job.params.destination, Some(Some(CollectionDestination { source: Some("user".into()), ..shown.clone() })), "pinned");
            }
            other => panic!("{other:?}"),
        }
        let body = seen_json(&seen).1;
        assert_eq!(body["destination"], serde_json::json!({ "vpath": "copies", "base": "from-peers", "layout": "{{ARTIST}}/{{ALBUM}}" }), "its source dropped");
        assert_eq!(body["scope"], "album");
        let now: CollectionDestination = serde_json::from_value(music).unwrap();
        assert_eq!(
            wait(client.plugin_job_start_async(COPY_PLUGIN, &row, None, Some(Some(&shown)), None)).unwrap(),
            JobStartAnswer::DestinationChanged(Some(Some(now))),
            "nothing started: where files land now"
        );
        seen_json(&seen);
        assert_eq!(
            wait(client.plugin_job_start_async(COPY_PLUGIN, &row, None, Some(None), None)).unwrap(),
            JobStartAnswer::DestinationChanged(Some(None)),
            "an explicit null: nowhere"
        );
        assert_eq!(seen_json(&seen).1["destination"], serde_json::Value::Null, "it showed nowhere");
        match wait(client.plugin_job_start_async(COPY_PLUGIN, &row, None, Some(Some(&shown)), None)) {
            Err(ApiError::Server { status: 409, message }) => assert!(message.starts_with("someone else"), "{message}"),
            other => panic!("another account's copy keeps its words: {other:?}"),
        }
        // A body that names no place, or one this client cannot read, is
        // never nowhere: what is drawn stays until the view is read again.
        for _ in 0..2 {
            assert_eq!(
                wait(client.plugin_job_start_async(COPY_PLUGIN, &row, None, Some(Some(&shown)), None)).unwrap(),
                JobStartAnswer::DestinationChanged(None)
            );
        }
    }

    #[test]
    fn a_server_from_before_the_pin_is_asked_again_without_the_destination() {
        // mStream before 2026-10-21 (v6.31.1, its master): the jobs route's
        // Joi body is strict — a 400 in its words for the key, no pin.
        let row = serde_json::json!({ "artist": "Boukmanflow", "title": "Late Train Verse", "peer": { "id": 1 } });
        let job = serde_json::json!({ "id": 9, "plugin": "federation-copy", "state": "queued", "params": { "scope": "album" } });
        let strict = || json_reply("400 Bad Request", serde_json::json!({ "error": "\"destination\" is not allowed" }));
        let (port, seen) = canned_server_bodies(vec![
            strict(),
            json_reply("202 Accepted", serde_json::json!({ "created": true, "job": job })),
            json_reply("400 Bad Request", serde_json::json!({ "error": "\"scope\" must be one of [album, artist]" })),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let shown = CollectionDestination { vpath: "copies".into(), layout: "{{ALBUMARTIST}}/{{ALBUM}}".into(), ..CollectionDestination::default() };
        match wait(client.plugin_job_start_async(COPY_PLUGIN, &row, Some(JobScope::Album), Some(Some(&shown)), None)).unwrap() {
            JobStartAnswer::Started(started) => assert_eq!(started.job.params.destination, None, "it reads as from before the pin"),
            other => panic!("{other:?}"),
        }
        assert!(seen_json(&seen).1.get("destination").is_some(), "asked with the place first");
        let again = seen_json(&seen).1;
        assert_eq!(again, serde_json::json!({ "recommendation": row, "scope": "album" }), "then without it, nothing else changed");
        // Any other 400 keeps its words, asked once.
        assert_eq!(
            PluginFailure::of(&wait(client.plugin_job_start_async(COPY_PLUGIN, &row, Some(JobScope::Album), Some(Some(&shown)), None)).unwrap_err()),
            PluginFailure::Refused { status: 400, words: "\"scope\" must be one of [album, artist]".into() }
        );
    }

    #[test]
    fn a_folder_copy_sends_its_landing_and_a_connected_server_lists_its_folder_and_tags() {
        let folder = serde_json::json!({ "source": "federation", "peer": { "id": 1, "name": "Stage Peer B" },
            "filepath": "peerlib/Boukmanflow/Borrowed Tapes", "title": "Borrowed Tapes" });
        let job = serde_json::json!({ "id": 3, "plugin": "federation-copy", "state": "queued",
            "params": { "scope": "folder", "landing": { "vpath": null, "path": "From Sam" } } });
        let accepted = || json_reply("202 Accepted", serde_json::json!({ "created": true, "job": job }));
        let (port, seen) = canned_server_bodies(vec![
            accepted(),
            accepted(),
            accepted(),
            accepted(),
            accepted(),
            json_reply("200 OK", serde_json::json!(["peerlib/Boukmanflow/Borrowed Tapes/01 - Rooftop Cypher.mp3", 7, "peerlib/Boukmanflow/Borrowed Tapes/CD 2/x.mp3"])),
            json_reply("200 OK", serde_json::json!({
                "peerlib/a.mp3": { "filepath": "peerlib/a.mp3", "metadata": { "artist": "Boukmanflow", "album": "Borrowed Tapes", "album-artist": "Boukmanflow" } },
                "peerlib/b.mp3": { "filepath": "peerlib/b.mp3", "metadata": null }
            })),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let shown = CollectionDestination { vpath: "copies".into(), layout: "{{ALBUMARTIST}}/{{ALBUM}}".into(), ..CollectionDestination::default() };
        let start = |landing: &JobLanding, scope: JobScope| {
            let answer = wait(client.plugin_job_start_async(COPY_PLUGIN, &folder, Some(scope), Some(Some(&shown)), Some(landing))).unwrap();
            assert!(matches!(answer, JobStartAnswer::Started(_)));
            seen_json(&seen).1
        };
        // As on the server: no landing at all.
        let mirror = start(&JobLanding::Mirror, JobScope::Folder);
        assert_eq!((mirror["scope"].as_str(), mirror.get("landing")), (Some("folder"), None));
        assert_eq!(mirror["recommendation"], folder, "the folder's recommendation as given");
        // Into a folder: the library and the folder; no library named, the path alone.
        let into = start(&JobLanding::Into { vpath: Some("copies".into()), path: "From Sam".into() }, JobScope::Folder);
        assert_eq!(into["landing"], serde_json::json!({ "vpath": "copies", "path": "From Sam" }));
        let root = start(&JobLanding::Into { vpath: None, path: String::new() }, JobScope::Folder);
        assert_eq!(root["landing"], serde_json::json!({ "path": "" }), "the destination's library, its top");
        // By your layout.
        assert_eq!(start(&JobLanding::Tags, JobScope::Folder)["landing"], serde_json::json!({ "tags": true }));
        // Another scope never carries one: the route refuses it there.
        assert!(start(&JobLanding::Tags, JobScope::Album).get("landing").is_none());
        // The folder's files, as the server names them; and their tags, in the order asked.
        let listed = wait(client.file_explorer_recursive_async("peerlib/Boukmanflow/Borrowed Tapes")).unwrap();
        assert_eq!(listed, ["peerlib/Boukmanflow/Borrowed Tapes/01 - Rooftop Cypher.mp3", "peerlib/Boukmanflow/Borrowed Tapes/CD 2/x.mp3"]);
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/file-explorer/recursive "), "{line}");
        assert_eq!(body, serde_json::json!({ "directory": "peerlib/Boukmanflow/Borrowed Tapes" }));
        let paths = vec!["peerlib/b.mp3".to_string(), "peerlib/a.mp3".to_string(), "peerlib/c.mp3".to_string()];
        let tagged = wait(client.metadata_batch_tracks_async(&paths)).unwrap();
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/db/metadata/batch "), "{line}");
        assert_eq!(body, serde_json::json!(paths));
        assert_eq!(tagged.iter().map(|t| t.filepath.as_str()).collect::<Vec<_>>(), ["peerlib/b.mp3", "peerlib/a.mp3", "peerlib/c.mp3"]);
        assert_eq!(tagged[1].metadata.album_artist.as_deref(), Some("Boukmanflow"), "the album's own credit");
        assert_eq!(tagged[0].metadata, TrackMetadata::default(), "no row there: no tags");
        assert_eq!(tagged[2].metadata, TrackMetadata::default(), "not answered: no tags");
    }

    #[test]
    fn a_save_puts_the_place_or_null_and_a_refusal_keeps_the_servers_words() {
        let view = serde_json::json!({
            "destination": { "vpath": "copies", "base": "from-peers", "layout": "{{ALBUMARTIST}}/{{ALBUM}}", "source": "user" },
            "saved": { "vpath": "copies", "base": "from-peers", "layout": "{{ALBUMARTIST}}/{{ALBUM}}" },
            "libraries": [{ "vpath": "music", "template": "{{ARTIST}}/{{YEAR}} - {{ALBUM}}" }, { "vpath": "copies", "template": null }],
            "defaultLayout": "{{ARTIST}}/{{ALBUM}}", "variables": ["ARTIST", "ALBUM", "YEAR", "GENRE", "ALBUMARTIST", "PEER"]
        });
        let refusal = "destination layout: Unknown variable {{ARTST}}. Supported: {{ARTIST}}, {{ALBUM}}, {{YEAR}}, {{GENRE}}, {{ALBUMARTIST}}, {{PEER}}";
        let (port, seen) = canned_server_bodies(vec![
            json_reply("200 OK", view),
            json_reply("200 OK", serde_json::json!({ "destination": null, "libraries": [] })),
            json_reply("400 Bad Request", serde_json::json!({ "error": refusal })),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let place = CollectionDestination {
            vpath: "copies".into(),
            base: "from-peers".into(),
            layout: "{{ALBUMARTIST}}/{{ALBUM}}".into(),
            source: Some("user".into()),
        };
        let saved = wait(client.collection_destination_save_async(Some(&place))).unwrap();
        assert_eq!(saved.destination.and_then(|d| d.source).as_deref(), Some("user"));
        assert_eq!(saved.libraries.len(), 2);
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("PUT /api/v1/discovery/collection/destination "), "{line}");
        assert_eq!(body, serde_json::json!({ "destination": { "vpath": "copies", "base": "from-peers", "layout": "{{ALBUMARTIST}}/{{ALBUM}}" } }));
        assert!(wait(client.collection_destination_save_async(None)).unwrap().destination.is_none());
        assert_eq!(seen_json(&seen).1, serde_json::json!({ "destination": null }), "back to the library default");
        let bad = CollectionDestination { layout: "{{ARTST}}/{{YEAR}} - {{ALBUM}}".into(), ..place };
        assert_eq!(
            PluginFailure::of(&wait(client.collection_destination_save_async(Some(&bad))).unwrap_err()),
            PluginFailure::Refused { status: 400, words: refusal.into() }
        );
        // Never a connected server's.
        let peer = Client::new("http://127.0.0.1:9").unwrap().with_peer(Some(3));
        assert!(matches!(wait(peer.collection_destination_save_async(None)), Err(ApiError::Config(_))));
        assert!(matches!(wait(peer.plugin_job_start_async(COPY_PLUGIN, &serde_json::json!({}), None, None, None)), Err(ApiError::Config(_))));
    }

    #[test]
    fn the_plugin_routes_are_never_asked_of_a_connected_server() {
        // Through the parent's proxy, or over the peer's own tunnel: refused
        // before any request (discovery-page clause 100).
        for client in [
            Client::new("http://127.0.0.1:9").unwrap().with_peer(Some(3)),
            Client::new("http://127.0.0.1:9").unwrap().with_compressed_art(true),
        ] {
            assert!(matches!(wait(client.discovery_plugins_async()), Err(ApiError::Config(_))));
            assert!(matches!(wait(client.plugin_jobs_async(None, None)), Err(ApiError::Config(_))));
            assert!(matches!(wait(client.plugin_jobs_lookup_batch_async(&[serde_json::json!({})])), Err(ApiError::Config(_))));
            // The Peer recs room's five: the room is hidden in a peer session,
            // and its asks are refused before any request all the same.
            let body = NetworkTasteRequest::new(30, Vec::new(), Vec::new(), 12, None);
            assert!(matches!(wait(client.taste_network_async(&body)), Err(ApiError::Config(_))));
            assert!(matches!(wait(client.p2p_peers_async()), Err(ApiError::Config(_))));
            assert!(matches!(wait(client.p2p_peer_add_async(&"a".repeat(64))), Err(ApiError::Config(_))));
            assert!(matches!(wait(client.plugin_preview_async("deezer", &serde_json::json!({}))), Err(ApiError::Config(_))));
            assert!(matches!(wait(client.plugin_job_async(7)), Err(ApiError::Config(_))));
        }
    }

    #[test]
    fn the_network_taste_posts_its_body_verbatim() {
        let tab = types::fixtures::KITCHEN;
        let (port, seen) = canned_server_bodies(vec![json_reply("200 OK", types::fixtures::json("taste_kitchen"))]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let pins = vec!["testlib/Vosto/Night Drive/01 - Highway.mp3".to_string()];
        let body = NetworkTasteRequest::new(30, pins, vec!["h1".into()], 1, Some(tab));
        let answer = wait(client.taste_network_async(&body)).unwrap();
        assert_eq!(answer.network.unwrap().results.len(), 5);
        let (line, sent) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/discovery/taste "), "{line}");
        assert_eq!(
            sent,
            serde_json::json!({
                "window": 30, "pin": ["testlib/Vosto/Night Drive/01 - Highway.mp3"], "exclude": ["h1"],
                "sources": ["network"], "newArtistsOnly": false, "limit": { "seeds": 1, "network": 32 },
                "networkOnRandomSeed": true, "networkPeers": [tab]
            })
        );
    }

    #[test]
    fn the_peers_route_reads_its_answer_and_keeps_a_403_and_a_404() {
        let (port, seen) = canned_server_bodies(vec![
            json_reply("200 OK", types::fixtures::json("peers_admin")),
            json_reply("403 Forbidden", serde_json::json!({ "error": "discovery P2P is disabled" })),
            json_reply("404 Not Found", serde_json::json!({ "error": "Not Found" })),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let answer = wait(client.p2p_peers_async()).unwrap();
        assert_eq!(answer, types::fixtures::peers("peers_admin"));
        assert!(answer.can_add && answer.peers.len() == 7);
        let (line, _) = seen_json(&seen);
        assert!(line.starts_with("GET /api/v1/discovery/p2p/peers "), "{line}");
        assert!(matches!(wait(client.p2p_peers_async()), Err(ApiError::Forbidden(_))));
        assert!(matches!(wait(client.p2p_peers_async()), Err(ApiError::NotFound(_))));
    }

    #[test]
    fn an_add_posts_its_id_and_keeps_every_status() {
        let id = types::fixtures::LIGHTHOUSE;
        let state = |state: &str, code: Option<&str>| {
            serde_json::json!({ "endpointId": id, "state": state, "code": code, "at": "2026-11-20T06:09:06.327Z" })
        };
        let (port, seen) = canned_server_bodies(vec![
            json_reply("202 Accepted", state("adding", None)),
            json_reply("200 OK", state("done", None)),
            json_reply("200 OK", state("failed", Some("no-room"))),
            json_reply("404 Not Found", serde_json::json!({ "error": "not-in-catalog" })),
            json_reply("409 Conflict", serde_json::json!({ "error": "blocked" })),
            json_reply("405 Method Not Allowed", serde_json::json!({ "error": "admin API is locked" })),
            Vec::new(),
            json_reply("401 Unauthorized", serde_json::json!({ "error": "no" })),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let add = || wait(client.p2p_peer_add_async(id));
        let adding = add().unwrap();
        assert_eq!((adding.status, adding.state.map(|s| s.state)), (202, Some(PeerAddKind::Adding)));
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/admin/discovery/p2p/peer-dbs/add "), "{line}");
        assert_eq!(body, serde_json::json!({ "endpointId": id }));
        assert_eq!(add().unwrap().state.map(|s| s.state), Some(PeerAddKind::Done));
        let no_room = add().unwrap();
        assert!(no_room.status == 200 && no_room.state.is_some_and(|s| s.no_room()));
        for status in [404, 409, 405] {
            assert_eq!(add().unwrap(), PeerAddAnswer { status, state: None });
        }
        // A socket that drops without an answer is no answer: status 0.
        assert_eq!(add().unwrap(), PeerAddAnswer { status: 0, state: None });
        assert!(matches!(add(), Err(ApiError::Unauthorized)));
    }

    #[test]
    fn a_preview_posts_the_lead_unchanged_and_a_429_stays_a_429() {
        let lead = types::fixtures::json("taste_all")["network"]["results"][2].clone();
        assert!(lead["peer"]["label"].is_string() && lead["tile"].is_object());
        let (port, seen) = canned_server_bodies(vec![
            json_reply("200 OK", types::fixtures::preview("preview_deezer")),
            json_reply("200 OK", types::fixtures::preview("preview_null")),
            json_reply("429 Too Many Requests", serde_json::json!({ "error": "Quota limit exceeded" })),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let clip = wait(client.plugin_preview_async("deezer", &lead)).unwrap().unwrap();
        assert_eq!(clip.url, "http://127.0.0.1:3996/preview/3.mp3");
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/discovery/plugins/deezer/resolve "), "{line}");
        assert_eq!(body, serde_json::json!({ "recommendation": lead }));
        assert_eq!(wait(client.plugin_preview_async("deezer", &lead)).unwrap(), None);
        assert!(matches!(
            wait(client.plugin_preview_async("deezer", &lead)),
            Err(ApiError::Server { status: 429, .. })
        ));
    }

    #[test]
    fn a_single_job_reads_its_answer() {
        let (port, seen) = canned_server_bodies(vec![
            json_reply("200 OK", serde_json::json!({ "job": { "id": 7, "plugin": "noop-acquire", "state": "succeeded" } })),
            json_reply("200 OK", serde_json::json!({ "job": null })),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let job = wait(client.plugin_job_async(7)).unwrap().unwrap();
        assert_eq!((job.id, job.plugin.as_str()), (7, "noop-acquire"));
        let (line, _) = seen_json(&seen);
        assert!(line.starts_with("GET /api/v1/discovery/plugin-jobs/7 "), "{line}");
        assert_eq!(wait(client.plugin_job_async(7)).unwrap(), None);
    }

    #[test]
    fn lookups_go_a_hundred_at_a_time_and_come_back_in_order() {
        let results = |n: usize, from: usize| {
            serde_json::json!({ "results": (0..n).map(|i| serde_json::json!({ "key": format!("text:{}", from + i), "keys": {}, "jobs": [] })).collect::<Vec<_>>() })
        };
        // The last chunk answers short: padded, so every row keeps its place.
        let (port, seen) = canned_server_bodies(vec![
            json_reply("200 OK", results(100, 0)),
            json_reply("200 OK", results(100, 100)),
            json_reply("200 OK", results(20, 200)),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let recs: Vec<serde_json::Value> = (0..230).map(|i| serde_json::json!({ "title": format!("t{i}"), "source": "federation" })).collect();
        let found = wait(client.plugin_jobs_lookup_batch_async(&recs)).unwrap();
        assert_eq!(found.len(), 230);
        assert_eq!(found[150].key.as_deref(), Some("text:150"));
        assert_eq!((found[219].key.as_deref(), found[229].key.as_deref()), (Some("text:219"), None));
        let sizes: Vec<usize> = (0..3)
            .map(|_| {
                let (line, body) = seen_json(&seen);
                assert!(line.starts_with("POST /api/v1/discovery/plugin-jobs/lookup/batch "), "{line}");
                body["recommendations"].as_array().unwrap().len()
            })
            .collect();
        assert_eq!(sizes, vec![100, 100, 30]);
    }

    #[test]
    fn the_jobs_list_cancel_clear_destination_and_links_read_their_answers() {
        let (port, seen) = canned_server_bodies(vec![
            json_reply("200 OK", serde_json::json!({ "jobs": [{ "id": 3, "plugin": "federation-copy", "state": "running", "progress": 0.5 }], "runner": { "running": 1, "active": true } })),
            json_reply("200 OK", serde_json::json!({ "outcome": "requested", "job": { "id": 3, "state": "running", "cancelRequested": true } })),
            json_reply("409 Conflict", serde_json::json!({ "error": "job 3 has already finished" })),
            json_reply("200 OK", serde_json::json!({ "removed": 4 })),
            json_reply("200 OK", serde_json::json!({ "destination": { "vpath": "demo", "base": "", "layout": "{{ARTIST}}/{{ALBUM}}", "source": "default" }, "libraries": [{ "vpath": "demo" }] })),
            json_reply("200 OK", serde_json::json!({ "result": { "links": [
                { "id": "mb", "label": "MusicBrainz", "url": "https://musicbrainz.org/search?q=x", "kind": "search" },
                { "id": "odd", "label": "Odd", "url": "javascript:alert(1)", "kind": "search" }
            ] } })),
            json_reply("200 OK", serde_json::json!({ "plugins": [{ "name": "federation-copy", "capabilities": ["acquire"], "scopes": ["song", "album"] }], "jobs": { "allowed": true } })),
        ]);
        let client = Client::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let list = wait(client.plugin_jobs_async(Some(JobState::Running), Some(900))).unwrap();
        assert_eq!((list.jobs.len(), list.runner.map(|r| r.running)), (1, Some(1)));
        assert!(seen_json(&seen).0.starts_with("GET /api/v1/discovery/plugin-jobs?state=running&limit=500 "));
        match wait(client.plugin_job_cancel_async(3)).unwrap() {
            CancelAnswer::Cancelled(c) => assert!(c.job.unwrap().cancel_requested && c.outcome.as_deref() == Some("requested")),
            other => panic!("{other:?}"),
        }
        assert!(seen_json(&seen).0.starts_with("POST /api/v1/discovery/plugin-jobs/3/cancel "));
        assert_eq!(wait(client.plugin_job_cancel_async(3)).unwrap(), CancelAnswer::AlreadyFinished, "a 409 is an answer");
        seen_json(&seen);
        assert_eq!(wait(client.plugin_jobs_clear_async()).unwrap().removed, 4);
        assert!(seen_json(&seen).0.starts_with("POST /api/v1/discovery/plugin-jobs/clear "));
        let dest = wait(client.collection_destination_async()).unwrap();
        assert_eq!(dest.destination.map(|d| d.vpath), Some("demo".into()));
        assert!(seen_json(&seen).0.starts_with("GET /api/v1/discovery/collection/destination "));
        let links = wait(client.plugin_links_async("links", &serde_json::json!({ "title": "x" }))).unwrap();
        assert_eq!(links.iter().map(|l| l.label.as_str()).collect::<Vec<_>>(), vec!["MusicBrainz"], "https only");
        let (line, body) = seen_json(&seen);
        assert!(line.starts_with("POST /api/v1/discovery/plugins/links/resolve "), "{line}");
        assert_eq!(body, serde_json::json!({ "recommendation": { "title": "x" } }));
        let listing = wait(client.discovery_plugins_async()).unwrap();
        assert!(listing.copies(JobScope::Album) && !listing.copies(JobScope::Artist));
    }

    #[test]
    fn a_request_that_gets_no_answer_never_says_its_url() {
        // A port nothing listens on: bound, then let go.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let client = Client::new(&format!("http://127.0.0.1:{port}"))
            .unwrap()
            .with_local_token(Some("bridge-secret".into()));
        let art = client.album_art("d.png", false).unwrap_err();
        let words = [client.admin_logs_download().unwrap_err(), client.ping().unwrap_err(), art];
        for e in words {
            let said = e.to_string();
            assert!(matches!(e, ApiError::Network(_)), "{said}");
            assert!(!said.contains("bridge-secret") && !said.contains("__lt"), "{said}");
        }
    }

    #[test]
    fn a_tunnel_client_carries_its_loopback_token_on_the_download() {
        let (port, seen) = canned_server(vec![reply("200 OK", "application/zip", b"PK\x05\x06")]);
        let client = Client::new(&format!("http://127.0.0.1:{port}"))
            .unwrap()
            .with_local_token(Some("bridge".into()));
        assert_eq!(client.admin_logs_download().expect("the zip"), b"PK\x05\x06");
        let head = seen.recv_timeout(Duration::from_secs(5)).unwrap();
        let request = head.lines().next().unwrap_or_default();
        assert!(request.starts_with("GET /api/v1/admin/logs/download?__lt=bridge "), "{request}");
    }
}
