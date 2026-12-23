//! Track actions (docs/ux-contracts/track-actions.md), the shared half: the
//! rating with its optimistic write and latest-wins revert (clauses 10–11),
//! add to playlist (12–14), and the full block a sheet or Song info asks for
//! (8, 15). Shell-agnostic — the GUI's sheet drives these today; the TUI
//! shares the plumbing and can bind keys to it later.

use super::*;
use crate::api::types::TrackMetadata;
use crate::tui::worker::dj_log;
use rust_i18n::t;

/// A rating write that is out, with what it replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatingWrite {
    pub filepath: String,
    pub previous: Option<u32>,
    pub seq: u64,
}

/// The server's playlist names for the add-to-playlist picker (clause 12):
/// not asked yet (or out), refused or not to be asked for, or listed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PlaylistNames {
    #[default]
    Unasked,
    Failed,
    Listed(Vec<String>),
}

impl PlaylistNames {
    /// The names, when the server answered.
    pub fn listed(&self) -> Option<&[String]> {
        match self {
            PlaylistNames::Listed(names) => Some(names),
            _ => None,
        }
    }
}

impl App {
    /// Whether a track's server takes the user's verbs at all: a peer's
    /// route is off the federation allowlist, and its rating or playlist
    /// would be someone else's (clauses 3 and 7).
    pub(crate) fn track_is_own(&self, origin: &Origin) -> bool {
        origin.peer.is_none()
    }

    /// Every copy of a track the shells draw — the queue's rows, the panes'
    /// rows shown or filtered, Search's hits, the playing track, the sheet's
    /// block — in one walk, so a fact learned about one reaches them all
    /// (clause 11).
    fn for_each_copy(&mut self, filepath: &str, mut f: impl FnMut(&mut TrackMetadata)) {
        let mut changed = false;
        for item in &mut self.queue.items {
            if item.filepath == filepath {
                let before = item.track.metadata.clone();
                f(&mut item.track.metadata);
                changed |= item.track.metadata != before;
            }
        }
        if changed {
            // The saved rows carry the tags too (contract clause 39) — but
            // a block that only confirms what the rows already say is no
            // reason to write them all again (performance audit #106).
            self.queue.touch();
        }
        for pane in [&mut self.files, &mut self.library, &mut self.search] {
            pane.for_each_track_mut(|track| {
                if track.filepath == filepath {
                    f(&mut track.metadata);
                }
            });
        }
        // Search's classes are made of its hits each time one is opened, and
        // a song may be a hit of three of them.
        if let Some(hits) = &mut self.search_hits {
            for hit in hits.title.iter_mut().chain(&mut hits.files).chain(&mut hits.lyrics) {
                if hit.filepath == filepath {
                    f(&mut hit.metadata);
                }
            }
        }
        if let Some(now) = &mut self.now_playing
            && now.filepath == filepath
        {
            f(&mut now.metadata);
        }
        if let Some(info) = &mut self.track_info
            && info.filepath == filepath
        {
            f(&mut info.metadata);
        }
    }

    fn patch_rating(&mut self, filepath: &str, rating: Option<u32>) {
        self.for_each_copy(filepath, |m| m.rating = rating);
    }

    /// The rating a track wears right now, from whichever copy is nearest.
    pub(crate) fn rating_of(&self, filepath: &str) -> Option<u32> {
        self.rating_known(filepath).flatten()
    }

    /// The nearest copy's rating — `Some(None)` for a copy that is unrated,
    /// `None` when the App holds no copy of the track at all, so a caller
    /// with a block of its own knows when to fall back on it.
    pub(crate) fn rating_known(&self, filepath: &str) -> Option<Option<u32>> {
        if let Some(info) = &self.track_info
            && info.filepath == filepath
        {
            return Some(info.metadata.rating);
        }
        if let Some(item) = self.queue.items.iter().find(|i| i.filepath == filepath) {
            return Some(item.metadata.rating);
        }
        for pane in [&self.files, &self.library, &self.search] {
            for entry in &pane.entries {
                if let Entry::Track { track, .. } = entry
                    && track.filepath == filepath
                {
                    return Some(track.metadata.rating);
                }
            }
        }
        self.now_playing.as_ref().filter(|t| t.filepath == filepath).map(|t| t.metadata.rating)
    }

    /// Rate a track (clauses 10–11): every copy changes at once, the write
    /// goes to the track's own server, and a refusal comes back with the
    /// write's number so only the latest one may revert.
    pub(crate) fn rate_track(&mut self, origin: &Origin, filepath: &str, rating: Option<u32>) -> Vec<Effect> {
        if !self.track_is_own(origin) {
            return Vec::new();
        }
        // The write goes to the row's own server or nowhere: a server that
        // cannot be reached right now is said, not swapped for the session's.
        let reach = match self.row_reach_checked(origin) {
            Ok(reach) => reach,
            Err(why) => {
                self.error(why);
                return Vec::new();
            }
        };
        let rating = rating.map(|r| r.min(10));
        let previous = self.rating_of(filepath);
        self.rating_seq += 1;
        let seq = self.rating_seq;
        self.rated_at.insert(filepath.to_string(), seq);
        self.rating_writes.push(RatingWrite { filepath: filepath.to_string(), previous, seq });
        self.patch_rating(filepath, rating);
        vec![Effect::Api(ApiCmd::RateSong { filepath: filepath.to_string(), rating, seq, reach })]
    }

    /// The server's answer to a rating write: a refusal puts the previous
    /// value back and says so — unless a newer write for the track has gone
    /// out since, in which case the newer one stands (the record's
    /// latest-tap-wins).
    pub(super) fn consume_rated(
        &mut self,
        filepath: String,
        _rating: Option<u32>,
        seq: u64,
        error: Option<String>,
    ) -> Vec<Effect> {
        let Some(at) = self.rating_writes.iter().position(|w| w.seq == seq) else {
            return Vec::new();
        };
        let write = self.rating_writes.remove(at);
        if let Some(why) = error {
            let newer = self.rating_writes.iter().any(|w| w.filepath == filepath && w.seq > seq);
            if !newer {
                self.patch_rating(&filepath, write.previous);
            }
            dj_log(format!("[rate] {filepath}: {why}"));
            self.error(t!("act.rating_failed"));
        }
        Vec::new()
    }

    /// Add a track to a playlist on its own server (clause 12); the server
    /// creates a playlist it does not know.
    pub(crate) fn add_to_playlist(&mut self, origin: &Origin, filepath: &str, playlist: &str) -> Vec<Effect> {
        if !self.track_is_own(origin) || playlist.trim().is_empty() {
            return Vec::new();
        }
        let reach = match self.row_reach_checked(origin) {
            Ok(reach) => reach,
            Err(why) => {
                self.error(why);
                return Vec::new();
            }
        };
        vec![Effect::Api(ApiCmd::AddToPlaylist {
            playlist: playlist.trim().to_string(),
            song: filepath.to_string(),
            reach,
        })]
    }

    /// The add landed, or did not (clauses 13–14): one sentence either way,
    /// and an open Playlists view learns of a new name.
    pub(super) fn consume_added_to_playlist(&mut self, playlist: String, error: Option<String>) -> Vec<Effect> {
        match error {
            None => {
                self.info(t!("act.added_to", name = playlist));
                self.consume_playlist_changed()
            }
            Some(why) => {
                self.error(t!("act.add_failed_why", why = why));
                Vec::new()
            }
        }
    }

    /// Ask a track's server for its full block (clause 8).
    pub(crate) fn fetch_track_info(&mut self, origin: &Origin, filepath: &str) -> Vec<Effect> {
        let reach = match self.row_reach_checked(origin) {
            Ok(reach) => reach,
            Err(why) => {
                self.error(why);
                return Vec::new();
            }
        };
        // Stamped with the rating clock, so a block that answers after a
        // newer write is known to carry an older rating — and with the row's
        // server, whose song's seed rows its tags fill (auto-dj decision 44).
        self.info_asked.insert(filepath.to_string(), (self.rating_seq, origin.clone()));
        vec![Effect::Api(ApiCmd::TrackInfo { filepath: filepath.to_string(), reach })]
    }

    /// The block arrived: kept for the sheet, its facts patched into the
    /// listing's copies where they were thinner, and its tags into the
    /// song's seed rows (auto-dj decision 44).
    pub(super) fn consume_track_info(&mut self, filepath: String, track: Option<Track>) {
        let asked = self.info_asked.remove(&filepath);
        let Some(mut track) = track else { return };
        if track.filepath != filepath {
            return;
        }
        // A rating written since the block was asked for is newer than the
        // block's copy (clause 10): the App's stands, in the block too, or
        // the sheet and the bar's card would show the older number while
        // the queue's row showed the new one (the review's race).
        if let (Some((asked, _)), Some(&written)) = (&asked, self.rated_at.get(&filepath))
            && written > *asked
        {
            track.metadata.rating = self.rating_of(&filepath);
        }
        let block = track.metadata.clone();
        let fill = |m: &mut TrackMetadata| {
            if m.title.is_none() {
                m.title = block.title.clone();
            }
            if m.artist.is_none() {
                m.artist = block.artist.clone();
            }
            if m.album.is_none() {
                m.album = block.album.clone();
            }
            if m.duration.is_none() {
                m.duration = block.duration;
            }
            if m.rating.is_none() {
                m.rating = block.rating;
            }
            if m.bpm.is_none() {
                m.bpm = block.bpm;
            }
            if m.musical_key.is_none() {
                m.musical_key = block.musical_key.clone();
            }
        };
        self.for_each_copy(&filepath, fill);
        // The song's seed rows learn its tags too (auto-dj decision 44): a
        // row the remote queued bare joined More like under its file name,
        // and a pin keeps what its row shows.
        if let Some((_, origin)) = asked {
            self.seeds.fill_tags(&SeedKey::new(&origin, &filepath), &block);
        }
        self.track_info = Some(track);
    }

    /// Ask a track's server for its playlist names (clause 12). Where it
    /// cannot be asked no answer will come: they could not be listed.
    pub(crate) fn fetch_playlist_names(&mut self, origin: &Origin) -> Vec<Effect> {
        self.playlist_names = PlaylistNames::Unasked;
        self.playlist_names_seq += 1;
        let reach = match self.row_reach_checked(origin) {
            Ok(reach) => reach,
            Err(why) => {
                self.playlist_names = PlaylistNames::Failed;
                self.error(why);
                return Vec::new();
            }
        };
        vec![Effect::Api(ApiCmd::PlaylistNames { reach, seq: self.playlist_names_seq })]
    }

    /// What the names asked for last come to, as their server says it.
    #[cfg(test)]
    pub(crate) fn names_answer(&self, names: Option<Vec<String>>) -> Event {
        Event::PlaylistNames { seq: self.playlist_names_seq, names }
    }
}
