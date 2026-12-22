//! The real api worker for the browser: the native api thread's job, done
//! with futures instead of a thread.
//!
//! Commands arrive from the shell's loop, each spawns onto the browser's
//! event loop (`spawn_local`), and whatever event the reply maps to is
//! queued, with a wake for the loop to fold it in on the next frame. The
//! command→endpoint logic itself is the same code the native thread runs —
//! worker::load_library and friends — awaited directly instead of parked on
//! the tokio runtime.
//!
//! What this worker does NOT speak: Quick Connect (the tunnel is iroh and
//! native), and mDNS discovery (no multicast in a browser) — the shell keeps
//! answering that one with canned servers so the tab demonstrates itself.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use wasm_bindgen_futures::spawn_local;

use super::Waker;
use crate::api::types::Capabilities;
use crate::api::{ApiError, Client};
use crate::tui::art;
use crate::tui::worker::{self, ApiCmd, Event};

/// Client plus what its server said it can do — replaced wholesale on every
/// successful connect, exactly like the native loop's `client`/`caps` pair.
struct Session {
    client: Rc<Client>,
    caps: Capabilities,
}

pub struct WebApi {
    session: Rc<RefCell<Option<Session>>>,
    queue: Rc<RefCell<VecDeque<Event>>>,
    /// A reply is an answer to something the user asked: it wakes the loop
    /// rather than waiting out the poll.
    wake: Waker,
}

impl WebApi {
    pub fn new(queue: Rc<RefCell<VecDeque<Event>>>, wake: Waker) -> Self {
        WebApi { session: Rc::new(RefCell::new(None)), queue, wake }
    }

    pub fn dispatch(&self, cmd: ApiCmd) {
        if matches!(cmd, ApiCmd::Shutdown) {
            return;
        }
        let session = self.session.clone();
        let queue = self.queue.clone();
        let wake = self.wake.clone();
        spawn_local(async move {
            let event = handle(&session, cmd).await;
            if let Some(event) = event {
                queue.borrow_mut().push_back(event);
                wake();
            }
        });
    }
}

/// One command, one reply — the async body of the native loop's match.
async fn handle(session: &Rc<RefCell<Option<Session>>>, cmd: ApiCmd) -> Option<Event> {
    match cmd {
        ApiCmd::Shutdown => None,

        // `self_signed` has no meaning here: the browser owns TLS trust.
        // One server, the page's own: no peers to aim at from here.
        ApiCmd::Connect { server, identity, token, self_signed: _, peer: _, local_token: _ } => {
            Some(connect(session, &server, &identity, token).await)
        }
        ApiCmd::FederationPeers { .. } => None,
        // The browser owns the network: a failed open is the source's fault.
        ApiCmd::Probe { server, .. } => Some(Event::Reachable { server, reachable: true }),

        ApiCmd::Login { server, identity, username, password, self_signed: _, local_token: _, peer: _ } => {
            Some(login(session, &server, &identity, &username, &password).await)
        }

        // The tunnel is iroh, not HTTP: the browser build has none.
        ApiCmd::TunnelOpen { id, .. } | ApiCmd::TunnelCredential { id, .. } => {
            Some(Event::TunnelFailed {
                id,
                rejected: false,
                why: "Quick Connect needs the native player — the tunnel is iroh, not HTTP"
                    .to_string(),
            })
        }
        ApiCmd::TunnelClose { id } => Some(Event::TunnelClosed { id }),
        // No peers to reach from the browser: the page's own server only.
        ApiCmd::DirectAccess { parent, id, .. } => Some(Event::DirectAccess {
            parent,
            id,
            answer: crate::api::types::DirectAnswer::Failed("direct access needs the native player".into()),
        }),
        ApiCmd::Retarget { identity, .. } => Some(Event::RetargetFailed {
            identity,
            why: "the browser build has one server, the page's own".into(),
            refused: None,
        }),

        ApiCmd::Browse(path) => {
            with_session(session, async |s| {
                s.client.file_explorer_async(&path).await.map(|l| Event::Listing(Box::new(l)))
            })
            .await
        }

        ApiCmd::Library { node, dest, generation } => {
            with_session(session, async |s| {
                worker::load_library(&s.client, &node)
                    .await
                    .map(|data| Event::Library { node: node.clone(), dest, data, generation })
            })
            .await
        }

        // The browser build has one client — the session's — so the DJ's
        // reach is not honoured here: its server is the browsed one.
        ApiCmd::AutoDj(request) => {
            with_session(session, async |s| {
                Ok(worker::pick_event(worker::autodj_pick(&s.client, &request).await, &request))
            })
            .await
        }

        ApiCmd::AutoDjSample { request, count } => {
            with_session(session, async |s| worker::autodj_sample(&s.client, &request, count).await)
                .await
        }

        // The plays go through the session's client here too (one client
        // in the browser); the shapers are the worker's.
        ApiCmd::ReportPlays { body, ids, .. } => {
            with_session(session, async |s| {
                Ok(worker::plays_reported_event(ids.clone(), s.client.report_plays_async(body.clone()).await))
            })
            .await
        }
        ApiCmd::Scrobble { filepath, .. } => {
            with_session(session, async |s| Ok(worker::scrobbled_event(&filepath, s.client.scrobble_async(&filepath).await)))
                .await
        }

        ApiCmd::DjProbe { identity, .. } => {
            with_session(session, async |s| {
                Ok(Event::DjProbed { identity: identity.clone(), info: worker::dj_probe(&s.client).await })
            })
            .await
        }

        ApiCmd::Genres { .. } => {
            with_session(session, async |s| worker::genres_event(s.client.genres_async().await)).await
        }

        ApiCmd::DjGenres { source, .. } => {
            with_session(session, async |s| worker::dj_genres_event(source, s.client.genre_list_async(source).await))
                .await
        }

        ApiCmd::DjRecent { identity, .. } => {
            with_session(session, async |s| {
                Ok(worker::dj_recent_event(
                    identity.clone(),
                    s.client.recently_played_async(worker::DJ_RECENT_ASK).await,
                ))
            })
            .await
        }

        // The track verbs (track-actions contract): the browser build has one
        // client, so a reach is the session's here too; the words are the
        // native worker's shapers.
        ApiCmd::RateSong { filepath, rating, seq, .. } => {
            with_session(session, async |s| {
                let result = s.client.rate_song_async(&filepath, rating).await;
                Ok(worker::rated_event(filepath.clone(), rating, seq, result))
            })
            .await
        }
        ApiCmd::AddToPlaylist { playlist, song, .. } => {
            with_session(session, async |s| {
                let result = s.client.playlist_add_song_async(&playlist, &song).await;
                Ok(worker::added_to_playlist_event(playlist.clone(), result))
            })
            .await
        }
        ApiCmd::TrackInfo { filepath, .. } => {
            with_session(session, async |s| {
                let result = s.client.metadata_async(&filepath).await;
                Ok(worker::track_info_event(filepath.clone(), result))
            })
            .await
        }
        ApiCmd::PlaylistNames { .. } => {
            with_session(session, async |s| Ok(worker::playlist_names_event(s.client.playlists_async().await)))
                .await
        }

        ApiCmd::Journey { start, end, length } => {
            with_session(session, async |s| {
                worker::journey(&s.client, &start, &end, length).await
            })
            .await
        }

        ApiCmd::SonicRandom { side } => {
            with_session(session, async |s| {
                s.client
                    .random_song_async(&crate::api::types::RandomSongRequest::default())
                    .await
                    .map(|r| Event::SonicRandom {
                        side,
                        track: r.songs.into_iter().next().map(Box::new),
                    })
            })
            .await
        }

        ApiCmd::DiscoveryProbe => {
            with_session(session, async |s| s.client.ping_async().await.map(|ping| worker::probe_event(&ping)))
                .await
        }

        // The Discover room: the native worker's shapers, so both builds
        // land the same events with the same words.
        ApiCmd::Taste { seq, generation, part, body } => {
            with_session(session, async |s| worker::taste(&s.client, seq, generation, part, &body).await).await
        }
        // The browser build has one client, the session's: a connected
        // server's album is not asked of its server here, and the App
        // queues the rows that matched instead.
        ApiCmd::TasteAlbum { name, artist, album_artist, generation, peer: Some(peer), play, .. } => {
            Some(Event::TasteAlbum { generation, tracks: None, name, artist, album_artist, peer: Some(peer), play })
        }
        ApiCmd::TasteAlbum { name, artist, album_artist, generation, play, .. } => {
            with_session(session, async |s| {
                let ask = worker::TasteAlbumAsk {
                    name: name.clone(),
                    artist: artist.clone(),
                    album_artist: album_artist.clone(),
                    peer: None,
                    play,
                };
                worker::taste_album(&s.client, ask, generation).await
            })
            .await
        }

        // The room's plug-ins (discovery-page clauses 100–149): the native
        // worker's shapers, against the page's own server — the session.
        ApiCmd::KeepGate { generation, .. } => {
            with_session(session, async |s| worker::keep_gate(&s.client, generation).await).await
        }
        ApiCmd::JobsLookup { seq, generation, recs, .. } => {
            with_session(session, async |s| worker::jobs_lookup(&s.client, seq, generation, &recs).await).await
        }
        ApiCmd::Jobs { seq, generation, .. } => {
            with_session(session, async |s| worker::jobs(&s.client, seq, generation).await).await
        }
        ApiCmd::JobStart { ticket, generation, plugin, rec, scope, destination, landing, .. } => {
            with_session(session, async |s| {
                let ask = worker::JobStartAsk {
                    plugin: &plugin,
                    rec: &rec,
                    scope,
                    destination: destination.as_ref().map(Option::as_ref),
                    landing: landing.as_ref(),
                };
                worker::job_start(&s.client, ticket, generation, ask).await
            })
            .await
        }
        ApiCmd::DestinationRead { seq, generation, .. } => {
            with_session(session, async |s| worker::destination_read(&s.client, seq, generation).await).await
        }
        ApiCmd::DestinationSave { seq, generation, destination, .. } => {
            with_session(session, async |s| worker::destination_save(&s.client, seq, generation, destination.as_ref()).await)
                .await
        }
        ApiCmd::DestinationFolders { seq, generation, path, .. } => {
            with_session(session, async |s| worker::destination_folders(&s.client, seq, generation, path.clone()).await)
                .await
        }
        ApiCmd::JobCancel { generation, id, .. } => {
            with_session(session, async |s| worker::job_cancel(&s.client, generation, id).await).await
        }
        ApiCmd::JobsClear { generation, .. } => {
            with_session(session, async |s| worker::jobs_clear(&s.client, generation).await).await
        }
        ApiCmd::PluginLinks { seq, generation, plugin, rec, .. } => {
            with_session(session, async |s| worker::plugin_links(&s.client, seq, generation, &plugin, &rec).await)
                .await
        }
        // The Peer recs room's door, through the native worker's shaper.
        // The browser shell never opens the room (it is the GUI's), but the
        // door answers here as it does there.
        ApiCmd::PeerRecs { generation, cmd } => {
            with_session(session, async |s| {
                crate::api::peer_recs_door::peer_recs(&s.client, cmd.clone())
                    .await
                    .map(|event| Event::PeerRecs { generation, event: Box::new(event) })
            })
            .await
        }
        // One client, the session's: the connected server's sizes are not
        // asked from here, the user's own library's are.
        ApiCmd::KeepFacts { seq, generation, ask, .. } => {
            with_session(session, async |s| {
                let facts = worker::keep_facts(None, &s.client, &ask).await;
                Ok(Event::KeepFacts { seq, generation, facts: Box::new(facts) })
            })
            .await
        }
        // One client here too: a connected server's folder is not read from
        // the browser build — "By your layout" draws its slots.
        ApiCmd::KeepFolderTags { seq, generation, .. } => Some(Event::KeepFolderTags { seq, generation, tracks: None }),
        // The album page's credit is the browsed server's own read: the session.
        ApiCmd::AlbumCredit { seq, generation, artist } => {
            with_session(session, async |s| {
                Ok(Event::AlbumCredit { seq, generation, rows: s.client.artist_album_rows_async(&artist).await.ok() })
            })
            .await
        }
        // Another server than the session's is not asked from here.
        ApiCmd::OwnPing { server, .. } => Some(Event::OwnPing { server, ping: None }),

        ApiCmd::Discover { node, seed, dest } => {
            with_session(session, async |s| {
                worker::discover(&s.client, &node, &seed, dest).await
            })
            .await
        }

        ApiCmd::SavePlaylist { name, files } => {
            with_session(session, async |s| {
                let count = files.len();
                s.client
                    .playlist_save_async(&name, &files)
                    .await
                    .map(|()| Event::PlaylistSaved { name: name.clone(), count })
            })
            .await
        }

        ApiCmd::CreatePlaylist { name } => {
            with_session(session, async |s| {
                worker::playlist_verb_event(worker::PlaylistVerb::Create(&name), s.client.playlist_new_async(&name).await)
            })
            .await
        }

        ApiCmd::RenamePlaylist { from, to } => {
            with_session(session, async |s| {
                worker::playlist_verb_event(
                    worker::PlaylistVerb::Rename(&from),
                    s.client.playlist_rename_async(&from, &to).await,
                )
            })
            .await
        }

        ApiCmd::DeletePlaylist { name } => {
            with_session(session, async |s| {
                worker::playlist_verb_event(worker::PlaylistVerb::Delete(&name), s.client.playlist_delete_async(&name).await)
            })
            .await
        }

        ApiCmd::Search { query, generation } => {
            // Over the whole of `with_session`, whose "not connected" is a
            // search's failure as much as a server's refusal is.
            with_session(session, async |s| {
                s.client.search_async(&query).await.map(|r| Event::SearchResults {
                    query: query.clone(),
                    results: Box::new(r),
                    generation,
                })
            })
            .await
            .map(|answered| worker::search_event(answered, query, generation))
        }

        // One server, the page's own: a row's reach is that server anyway.
        // Every cover the App asks of the browser build is `small` — it
        // keeps no source bytes, and the 256 px copy decodes on the page's
        // one thread in a millisecond where an original took tens
        // (performance audit #92).
        ApiCmd::AlbumArt { file, small, .. } => {
            // The waveform's rule, exactly as the native worker applies
            // it: a 404 or undecodable bytes settle as "no art"; a
            // transport failure — or no session yet — is not an answer
            // and gives the slot back. Not `with_session`, whose "not
            // connected" error toast is precisely what art must never
            // raise.
            let client = session.borrow().as_ref().map(|s| s.client.clone());
            let (art, settled) = match client {
                Some(c) => match c.album_art_async(&file, small).await {
                    Ok(bytes) => (art::decode(&bytes), true),
                    Err(ApiError::NotFound(_)) => (None, true),
                    Err(_) => (None, false),
                },
                None => (None, false),
            };
            Some(Event::AlbumArt { file, art, settled, small })
        }

        // No art lanes here: the browser already asks a host six at a
        // time, so there is nothing queued to withdraw.
        ApiCmd::ArtWithdraw { .. } => None,

        ApiCmd::Waveform { filepath, .. } => {
            // Art's rule, for the same reason: a shape nobody could draw is
            // not worth the "not connected" toast `with_session` would raise.
            let client = session.borrow().as_ref().map(|s| s.client.clone());
            // Not connected is not an answer either, so it leaves the slot
            // free for the next attempt exactly as a failed fetch does.
            let (bars, settled) = match client {
                Some(c) => match c.waveform_async(&filepath).await {
                    Ok(bars) => (bars, true),
                    Err(_) => (None, false),
                },
                None => (None, false),
            };
            Some(Event::Waveform { filepath, bars, settled })
        }
    }
}

/// The web copy of the native `connect`: build a client, ping, and store the
/// session on success. No tunnel arm — the identity and the endpoint are
/// always the same URL here.
async fn connect(
    session: &Rc<RefCell<Option<Session>>>,
    server: &str,
    identity: &str,
    token: Option<String>,
) -> Event {
    let client = match Client::new(server) {
        Ok(c) => c.with_token(token.clone()),
        Err(e) => return Event::Error(e.to_string()),
    };
    match client.ping_async().await {
        Ok(ping) => {
            let server = client.server();
            let caps = Capabilities::from(&ping);
            *session.borrow_mut() = Some(Session { client: Rc::new(client), caps });
            Event::Connected {
                server,
                id: identity.to_string(),
                username: None,
                token,
                ping: Box::new(ping),
            }
        }
        // Reaching the server and being asked to sign in is a normal outcome
        // of picking one, not an authorization failure.
        Err(ApiError::Unauthorized) => {
            Event::NeedsLogin { server: client.server(), id: identity.to_string(), token }
        }
        Err(e) => Event::Error(e.to_string()),
    }
}

/// The web copy of the native `login`, minus the tunnel bookkeeping.
async fn login(
    session: &Rc<RefCell<Option<Session>>>,
    server: &str,
    identity: &str,
    username: &str,
    password: &str,
) -> Event {
    let client = match Client::new(server) {
        Ok(c) => c,
        Err(e) => return Event::Error(e.to_string()),
    };
    let token = match client.login_async(username, password).await {
        Ok(resp) => resp.token,
        Err(ApiError::Unauthorized) => {
            return Event::Error("login failed — check the username and password".into());
        }
        Err(e) => return Event::Error(e.to_string()),
    };
    let client = client.with_token(Some(token.clone()));
    match client.ping_async().await {
        Ok(ping) => {
            let server = client.server();
            let caps = Capabilities::from(&ping);
            *session.borrow_mut() = Some(Session { client: Rc::new(client), caps });
            Event::Connected {
                server,
                id: identity.to_string(),
                username: Some(username.to_string()),
                token: Some(token),
                ping: Box::new(ping),
            }
        }
        Err(e) => Event::Error(e.to_string()),
    }
}

/// The web copy of the native `with_client`, one `await` deeper.
async fn with_session<F>(session: &Rc<RefCell<Option<Session>>>, f: F) -> Option<Event>
where
    F: AsyncFnOnce(&Session) -> Result<Event, ApiError>,
{
    // Cloned out rather than held across the await: a borrow across a
    // suspension point would panic the next dispatch that lands mid-request.
    let current = match &*session.borrow() {
        Some(s) => Session { client: s.client.clone(), caps: s.caps },
        None => return Some(Event::Error("not connected to a server".into())),
    };
    match f(&current).await {
        Ok(event) => Some(event),
        // Only 401 means the session is no good; 403 is a permission or
        // feature-flag answer that shouldn't bounce the user to a login form.
        Err(ApiError::Unauthorized) => {
            Some(Event::Unauthorized { token: current.client.token().map(str::to_string) })
        }
        Err(e) => Some(Event::Error(e.to_string())),
    }
}
