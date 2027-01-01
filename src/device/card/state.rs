//! `/.mstream/state.json`: the card's identity and settings, the software's
//! private file (the firmware repo's docs/METADATA.md 2.12.7; the transfer
//! plan's 2.10). The device never opens it. Schema 1 holds, so far:
//!
//! - `cardId`: the card id of the root it was written beside (2.5.2), as a
//!   hex string; a file naming another is another identity's;
//! - `label`: the listener's name for the card;
//! - `volumeSerial`: the FAT volume serial it was written on, as Windows and
//!   Linux read it (`1A2B-3C4D`), and `volumeUuid`, the stand-in a Mac reads
//!   instead (the two can't be compared, so each is kept beside the other);
//! - `created`: when this identity was set up, in Unix seconds;
//! - `plays`: the play log's posted mark of each device and epoch (2.20.6),
//!   once a run has settled any of the card's plays;
//! - `giftPlays`: of each device and epoch, the ranges of seqs counted as
//!   plays of the card's times as someone else's ([`State::gifts`]), each
//!   `{deviceId, epoch, from, to}`, written by the write that settled them;
//!   absent: none;
//! - `set`: for a card of a multi-card set, the set's whole table and this
//!   card's index in it ([`span`](super::span));
//! - `wavesNone`: the generation of the root a run left when it had asked the
//!   server for every waveform the card lacked and got none ([`State::waves_none`]);
//! - `wavesNoFfmpeg`: the runs in a row whose asking came to no more than a
//!   server with no ffmpeg to make them ([`State::waves_no_ffmpeg`]);
//! - `autoDjOwed`: true while the Auto DJ index the root names was kept for
//!   files it wasn't made for, so the next run makes it again
//!   ([`State::autodj_owed`]); absent: not owed;
//! - `target`: `"folder"` in the state file of a folder on one of this
//!   computer's drives, whose files a computer reads ([`State::folder`]);
//!   absent: a player's card. A sync of one kind never runs on the other;
//!
//! and the sync's settings ([`Settings`]), written once a sync has stored
//! them: `sources` (each server the card is filled from, by its URL's key
//! and the nickname this computer shows for it, with its libraries and
//! what the sync keeps of its manifest, the files of it that keep failing
//! among them ([`Failing`]); and each federation peer, by its
//! parent's key and its id there, with its iroh identity: [`PeerSource`]),
//! `layout`, `conversion`, `covers`,
//! `autoDj`, `removal`, and `art` (which art each album's thumbnail was made
//! from: 2.12.1, step 10). Every member this software doesn't know is kept,
//! unchanged, whenever it writes the file again (2.12.7), at the top level
//! and in each object of the settings it rewrites, as config.rs keeps a
//! newer player's settings.
//!
//! **Privacy** (2.10, 2.12.7): no URL, token, user name, host name or IP
//! address is ever written. The free text is the label, a server's
//! nickname and its libraries' names; a label or a nickname that names a
//! place on a network isn't written ([`label_fault`], [`looks_like_address`]).
//!
//! **A copied card** (2.10): a card's files copied onto another volume keep
//! its id, and its state file still names the serial it was written on —
//! another serial, of the same kind, than the one read now ([`copied`]).

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use serde_json::{Map, Value};

use super::contract::device_txt::DeviceTxt;
use super::contract::msmf::Ack;
use super::contract::prim::hex as hex_bytes;
use super::engine::Removal;
use super::span::Set;
use super::volume::{Private, STATE_VERSION, Serial};
use crate::api::types::TranscodeInfo;
use crate::api::urls::{TransferBitrate, TransferCodec};

/// The file's own `format` (2.12.7).
pub(crate) const FORMAT: &str = "mstream-card-state";

/// The members schema 1 reads and writes; every other member is kept.
const KNOWN: [&str; 15] = [
    "format", "version", "seq", "cardId", "label", "volumeSerial", "volumeUuid", "created", "plays",
    "giftPlays", "set", "wavesNone", "wavesNoFfmpeg", "autoDjOwed", "target",
];

/// `target`'s word for a folder.
const FOLDER: &str = "folder";

/// The settings' members ([`Settings`]).
const SETTINGS: [&str; 7] =
    ["sources", "layout", "conversion", "covers", "autoDj", "removal", "art"];

/// The longest label, in characters.
pub(crate) const LABEL_CHARS: usize = 64;

/// A card's identity and settings, as its state file holds them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct State {
    /// The card id it names: the root's, when it is this card's own.
    pub(crate) card_id: u64,
    /// The seq of the file it was read from; 0 for one not on the card yet.
    pub(crate) seq: u64,
    pub(crate) label: String,
    /// The volume serials it was written on: FAT's own, and a Mac's
    /// stand-in.
    pub(crate) fat_serial: Option<u32>,
    pub(crate) uuid: Option<String>,
    /// Unix seconds.
    pub(crate) created: u64,
    /// The play log's posted mark of each device and epoch (2.20.6): its
    /// plays up to the seq are settled, or weren't to be sent. The next
    /// commit's ACKS follow them (2.5.6).
    pub(crate) plays: Vec<Ack>,
    /// The gift ranges of each device and epoch (clause 61): the seqs
    /// counted as plays of the card's times as someone else's, by the write
    /// that settled them. Every look, on any computer, counts a play in one
    /// as such, whatever the settings say now: never mapped, never sent. A
    /// play below a range, one mapped before the card was marked, is the
    /// listener's own. None in a state file older than them.
    pub(crate) gifts: Vec<GiftRange>,
    /// The multi-card set the card is a card of, its whole table.
    pub(crate) set: Option<Set>,
    /// The file names a set this software can't read (a newer player's):
    /// kept as it is, and the card isn't synced.
    pub(crate) set_unread: bool,
    /// The generation of the root a run left when it had asked the server for
    /// every waveform the card lacked and got none, so that no file came of it.
    /// A look at that root offers no sync for them: it would come back to the
    /// same, every time (the waveform index itself keeps no "asked, none":
    /// WAVEFORM-INDEX.md 12). Any run asks again, and any commit passes it by.
    pub(crate) waves_none: Option<u32>,
    /// The runs in a row that left the card no row and every recording answered,
    /// some only with a server that had no ffmpeg to make theirs. That is no
    /// [`State::waves_none`] of itself: a server bringing its ffmpeg up says the
    /// same, and a look goes on offering the sync. Enough of them, and it is one.
    pub(crate) waves_no_ffmpeg: u32,
    /// The Auto DJ index the root names was kept (vectors that didn't come,
    /// the listener's stop) for files it wasn't made for: the next run makes
    /// it again, even one that reads nothing new. Cleared once one is made,
    /// or the server says it has none to give.
    pub(crate) autodj_owed: bool,
    /// Not a player's card: a folder on one of this computer's drives, its
    /// files as the server has them for a computer to read. Said once, by
    /// the set-up that made it, and kept by every write after: a card's sync
    /// stops at it, and a folder's at a state file without it.
    pub(crate) folder: bool,
    pub(crate) settings: Settings,
    /// Every member this software doesn't know, by name.
    pub(crate) keep: BTreeMap<String, Value>,
}

impl State {
    /// A new card's state: set up now, on the volume of `serial`.
    pub(crate) fn new(card_id: u64, label: &str, serial: Option<&Serial>, created: u64) -> State {
        let mut state = State { card_id, label: label.to_string(), created, ..State::default() };
        state.saw(serial);
        state
    }

    /// The state the card's settled file holds (2.12.7's read); None when it
    /// has no valid one.
    pub(crate) fn of(private: &Private) -> Option<State> {
        let object = private.value.as_ref()?.as_object()?;
        let text = |key: &str| object.get(key).and_then(Value::as_str);
        let fat_serial = text("volumeSerial").and_then(|t| match Serial::parse(t) {
            Serial::Fat(n) => Some(n),
            Serial::Uuid(_) => None,
        });
        let set_value = object.get("set").filter(|v| !v.is_null());
        let set = set_value.and_then(Set::read);
        let set_unread = set_value.is_some() && set.is_none();
        // A `target` this software doesn't know the word of (a newer
        // player's kind) is kept as it is, and stops a run ([`State::other`]).
        let folder = text("target") == Some(FOLDER);
        let unread = |name: &str| (name == "set" && set_unread) || (name == "target" && !folder);
        let known = |name: &str| (KNOWN.contains(&name) && !unread(name)) || SETTINGS.contains(&name);
        let keep = object.iter().filter(|(name, _)| !known(name));
        Some(State {
            card_id: text("cardId").and_then(from_hex).unwrap_or(0),
            seq: private.seq,
            label: text("label").unwrap_or_default().to_string(),
            fat_serial,
            uuid: text("volumeUuid").map(str::to_string),
            created: object.get("created").and_then(Value::as_u64).unwrap_or(0),
            plays: object.get("plays").map_or_else(Vec::new, marks_of),
            gifts: object.get("giftPlays").map_or_else(Vec::new, ranges_of),
            set,
            set_unread,
            waves_none: object.get("wavesNone").and_then(Value::as_u64).and_then(|g| u32::try_from(g).ok()),
            waves_no_ffmpeg: object
                .get("wavesNoFfmpeg")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0),
            autodj_owed: object.get("autoDjOwed").and_then(Value::as_bool).unwrap_or(false),
            folder,
            settings: Settings::read(object),
            keep: keep.map(|(name, value)| (name.clone(), value.clone())).collect(),
        })
    }

    /// The file names a kind of target this software doesn't know (`target`
    /// with another word than a folder's): a newer player's, which this one
    /// must not sync by a card's rules or a folder's.
    pub(crate) fn other(&self) -> bool {
        self.keep.contains_key("target")
    }

    /// The serial it names of `now`'s kind: the one to compare `now` with.
    pub(crate) fn serial_like(&self, now: &Serial) -> Option<Serial> {
        match now {
            Serial::Fat(_) => self.fat_serial.map(Serial::Fat),
            Serial::Uuid(_) => self.uuid.clone().map(Serial::Uuid),
        }
    }

    /// The volume it is written on now: its serial of that kind, the other
    /// kind's kept.
    pub(crate) fn saw(&mut self, serial: Option<&Serial>) {
        match serial {
            Some(Serial::Fat(n)) => self.fat_serial = Some(*n),
            Some(Serial::Uuid(text)) => self.uuid = Some(text.clone()),
            None => {}
        }
    }

    /// The file for its write of `seq` (2.12.7): UTF-8 JSON, no byte-order
    /// mark, one object — this software's members, then every member it
    /// doesn't know, unchanged.
    pub(crate) fn text(&self, seq: u64) -> Vec<u8> {
        let mut members: Vec<(&str, Value)> = vec![
            ("format", FORMAT.into()),
            ("version", STATE_VERSION.into()),
            ("seq", seq.into()),
            ("cardId", hex(self.card_id).into()),
            ("label", self.label.as_str().into()),
        ];
        if let Some(n) = self.fat_serial {
            members.push(("volumeSerial", Serial::Fat(n).to_string().into()));
        }
        if let Some(uuid) = &self.uuid {
            members.push(("volumeUuid", uuid.as_str().into()));
        }
        members.push(("created", self.created.into()));
        if !self.plays.is_empty() {
            members.push(("plays", marks_value(&self.plays)));
        }
        if !self.gifts.is_empty() {
            members.push(("giftPlays", ranges_value(&self.gifts)));
        }
        if let Some(set) = &self.set {
            members.push(("set", set.value(set.slot_of(self.card_id).map(|i| i + 1))));
        }
        if let Some(generation) = self.waves_none {
            members.push(("wavesNone", generation.into()));
        }
        if self.waves_no_ffmpeg > 0 {
            members.push(("wavesNoFfmpeg", self.waves_no_ffmpeg.into()));
        }
        if self.autodj_owed {
            members.push(("autoDjOwed", true.into()));
        }
        if self.folder {
            members.push(("target", FOLDER.into()));
        }
        members.extend(self.settings.members());
        members.extend(self.keep.iter().map(|(name, value)| (name.as_str(), value.clone())));
        let json = |v: &Value| serde_json::to_string(v).unwrap_or_default();
        let line = |(name, value): &(&str, Value)| {
            format!("  {}: {}", json(&(*name).into()), json(value))
        };
        let lines: Vec<String> = members.iter().map(line).collect();
        format!("{{\n{}\n}}\n", lines.join(",\n")).into_bytes()
    }
}

/// A card id as the private files spell one (2.12.7: integers that may pass
/// 2^53 are hex strings): `0x5EEDC0DE0A1B2C3D`.
pub(crate) fn hex(id: u64) -> String {
    format!("0x{id:016X}")
}

/// A hex string of at most 16 digits, `0x` first, in either case.
pub(crate) fn from_hex(text: &str) -> Option<u64> {
    let digits = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))?;
    let hex = (1..=16).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
    if hex { u64::from_str_radix(digits, 16).ok() } else { None }
}

/// A device id as a play's id spells it: 12 hex digits, in either case.
pub(crate) fn device_of(text: &str) -> Option<[u8; 6]> {
    if text.len() != 12 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut id = [0u8; 6];
    for (i, b) in id.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(id)
}

/// Posted marks as the private files hold them: `[{"deviceId":
/// "00005e005301", "epoch": "0x1122334455667788", "seq": 7}, …]`, in ACKS's
/// order. An entry that isn't one is left out, and of a device and epoch
/// named twice the higher seq is taken.
pub(crate) fn marks_of(value: &Value) -> Vec<Ack> {
    let mut marks: BTreeMap<([u8; 6], u64), u32> = BTreeMap::new();
    for item in value.as_array().into_iter().flatten() {
        let device_id = item.get("deviceId").and_then(Value::as_str).and_then(device_of);
        let epoch = item.get("epoch").and_then(Value::as_str).and_then(from_hex);
        let seq = item.get("seq").and_then(Value::as_u64).and_then(|s| u32::try_from(s).ok());
        let (Some(device_id), Some(epoch), Some(seq)) = (device_id, epoch, seq) else { continue };
        let mark = marks.entry((device_id, epoch)).or_insert(0);
        *mark = (*mark).max(seq);
    }
    marks.into_iter().map(|((device_id, epoch), seq)| Ack { device_id, epoch, seq }).collect()
}

/// [`marks_of`]'s form of `marks`.
pub(crate) fn marks_value(marks: &[Ack]) -> Value {
    let mut marks = marks.to_vec();
    marks.sort();
    let mark = |a: &Ack| {
        let mut object = Map::new();
        object.insert("deviceId".into(), hex_bytes(&a.device_id).into());
        object.insert("epoch".into(), hex(a.epoch).into());
        object.insert("seq".into(), a.seq.into());
        Value::Object(object)
    };
    Value::Array(marks.iter().map(mark).collect())
}

/// The seqs of one device and epoch's log counted as plays of a card's
/// time as someone else's (clause 61): `from` to `to`, both counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct GiftRange {
    pub(crate) device_id: [u8; 6],
    pub(crate) epoch: u64,
    pub(crate) from: u32,
    pub(crate) to: u32,
}

impl GiftRange {
    /// The one seq `seq` of a device and epoch.
    pub(crate) fn one(device_id: [u8; 6], epoch: u64, seq: u32) -> GiftRange {
        GiftRange { device_id, epoch, from: seq, to: seq }
    }

    /// Holds that play.
    pub(crate) fn holds(&self, device_id: [u8; 6], epoch: u64, seq: u32) -> bool {
        (self.device_id, self.epoch) == (device_id, epoch) && (self.from..=self.to).contains(&seq)
    }
}

/// `ranges` in order, each device and epoch's overlapping or touching ones
/// made one: no seq lies between two touching ranges, so none is added.
pub(crate) fn merged(mut ranges: Vec<GiftRange>) -> Vec<GiftRange> {
    ranges.sort();
    let mut out: Vec<GiftRange> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(last)
                if (last.device_id, last.epoch) == (r.device_id, r.epoch)
                    && r.from <= last.to.saturating_add(1) =>
            {
                last.to = last.to.max(r.to);
            }
            _ => out.push(r),
        }
    }
    out
}

/// `giftPlays`' ranges: each `{deviceId, epoch, from, to}`. One a
/// development build wrote as a ceiling, `{deviceId, epoch, seq}`, is the
/// range from 0 to it; a malformed one is passed over.
pub(crate) fn ranges_of(value: &Value) -> Vec<GiftRange> {
    let mut ranges = Vec::new();
    for item in value.as_array().into_iter().flatten() {
        let device_id = item.get("deviceId").and_then(Value::as_str).and_then(device_of);
        let epoch = item.get("epoch").and_then(Value::as_str).and_then(from_hex);
        let seq = |name| item.get(name).and_then(Value::as_u64).and_then(|s| u32::try_from(s).ok());
        let span = match (seq("from"), seq("to"), seq("seq")) {
            (Some(from), Some(to), _) if from <= to => Some((from, to)),
            (None, None, Some(to)) => Some((0, to)),
            _ => None,
        };
        let (Some(device_id), Some(epoch), Some((from, to))) = (device_id, epoch, span) else { continue };
        ranges.push(GiftRange { device_id, epoch, from, to });
    }
    merged(ranges)
}

/// [`ranges_of`]'s form of `ranges`.
pub(crate) fn ranges_value(ranges: &[GiftRange]) -> Value {
    let range = |r: &GiftRange| {
        let mut object = Map::new();
        object.insert("deviceId".into(), hex_bytes(&r.device_id).into());
        object.insert("epoch".into(), hex(r.epoch).into());
        object.insert("from".into(), r.from.into());
        object.insert("to".into(), r.to.into());
        Value::Object(object)
    };
    Value::Array(merged(ranges.to_vec()).iter().map(range).collect())
}

// ── The sync's settings ─────────────────────────────────────────────────────

/// Where the card keeps each library (2.8.6; the transfer plan's U2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Layout {
    /// As the card has it; for a card with no ledger yet, `/music/<vpath>/`
    /// when the selection holds more than one library.
    #[default]
    Auto,
    /// `/music/<rel>`, the vpath dropped.
    Plain,
    /// `/music/<vpath>/<rel>`, a LIBR root each.
    Vpath,
}

impl Layout {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Layout::Auto => "auto",
            Layout::Plain => "plain",
            Layout::Vpath => "vpath",
        }
    }

    pub(crate) fn of_word(word: &str) -> Option<Layout> {
        [Layout::Auto, Layout::Plain, Layout::Vpath].into_iter().find(|l| l.word() == word)
    }

    /// The engine's knob ([`super::engine::Knobs::vpath`]).
    pub(crate) fn vpath(self) -> Option<bool> {
        match self {
            Layout::Auto => None,
            Layout::Plain => Some(false),
            Layout::Vpath => Some(true),
        }
    }
}

/// Which files are converted (2.5, section 6's default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Convert {
    /// Only what the player can't play.
    #[default]
    Unplayable,
    /// Everything, to save room: but a file already in the codec at no more
    /// than the bitrate.
    Everything,
}

impl Convert {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Convert::Unplayable => "unplayable",
            Convert::Everything => "everything",
        }
    }

    pub(crate) fn of_word(word: &str) -> Option<Convert> {
        [Convert::Unplayable, Convert::Everything].into_iter().find(|c| c.word() == word)
    }
}

/// What a conversion makes: section 6's default, Opus at 192 kbit/s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Conversion {
    pub(crate) convert: Convert,
    pub(crate) codec: TransferCodec,
    pub(crate) bitrate: TransferBitrate,
}

impl Default for Conversion {
    fn default() -> Conversion {
        let (codec, bitrate) = (TransferCodec::Opus, TransferBitrate::K192);
        Conversion { convert: Convert::Unplayable, codec, bitrate }
    }
}

/// A server the card is filled from (the transfer plan's 2.10): known by
/// its URL's key (2.5.1) and the nickname this computer shows for it, never
/// by its address.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Source {
    pub(crate) url_key: u64,
    /// As the listener knows it ("Home"); "" for none, and for one that
    /// names a place on a network, which is never written.
    pub(crate) nickname: String,
    /// The selection: its libraries, by vpath.
    pub(crate) libraries: Vec<String>,
    /// The keys the listener said are this server too (2.5.1, 2.11's key
    /// rule): its other addresses.
    pub(crate) confirmed: Vec<u64>,
    /// Its manifest's revision as the last whole sync read it, kept here
    /// when the server isn't server 0, whose revision is the root's
    /// (2.10.2).
    pub(crate) revision: String,
    /// The settings the last whole read planned with ([`Settings::plan_key`]
    /// and the selection): another, and a 304 can't stand for a listing.
    pub(crate) plan_key: u64,
    /// When the manifest was last read whole (Unix seconds), and the runs
    /// since: a 304 is only "probably unchanged", so a run reads it whole
    /// again every 7 days or 10th run (2.10.2).
    pub(crate) full_read: u64,
    pub(crate) runs: u32,
    /// Its files the last runs failed to put on the card, as the listing
    /// said them then (`failing`): one that failed [`GIVE_UP_RUNS`] runs in a
    /// row is passed over until it changes, so it no longer holds back the
    /// revision every run reads the manifest whole for.
    pub(crate) failing: Vec<Failing>,
    /// The last run's every fetch of the server's own files failed, so it
    /// added no run to their counts (`faultRun`; absent: false): the next
    /// such run counts them, so files that always fail are still passed
    /// over.
    pub(crate) fault_run: bool,
    /// The object as read: the members this software doesn't know stay.
    raw: Kept,
}

/// The runs in a row a file of a server fails in before the sync passes it
/// over, its revision stored again ([`Source::failing`]).
pub(crate) const GIVE_UP_RUNS: u32 = 3;

/// A file of a server that failed: its server path, `modified` and size as
/// the listing gave them (0: none), and the runs in a row it failed in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Failing {
    pub(crate) path: String,
    pub(crate) modified: u64,
    pub(crate) size: u64,
    pub(crate) tries: u32,
}

impl Failing {
    fn object(&self) -> Value {
        let mut object = Map::new();
        object.insert("path".into(), self.path.as_str().into());
        object.insert("modified".into(), self.modified.into());
        object.insert("size".into(), self.size.into());
        object.insert("tries".into(), self.tries.into());
        Value::Object(object)
    }

    fn read(value: &Value) -> Option<Failing> {
        let path = value.get("path")?.as_str()?.to_string();
        let number = |key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
        let tries = u32::try_from(number("tries")).unwrap_or(u32::MAX);
        Some(Failing { path, modified: number("modified"), size: number("size"), tries })
    }

    /// The file as the listing says it now is the one that failed.
    pub(crate) fn is(&self, path: &str, modified: u64, size: u64) -> bool {
        self.path == path && self.modified == modified && self.size == size
    }

    /// It failed often enough to be passed over.
    pub(crate) fn given_up(&self) -> bool {
        self.tries >= GIVE_UP_RUNS
    }
}

/// A federation peer the card is filled from (2.5.5; the transfer plan's
/// 2.15): known by its parent's URL key and its id in the parent's peer
/// list, and by its iroh identity, which tells a peer paired again under an
/// id another one had from the one the card's files came from. An older
/// player keeps the entry whole: it names no `serverUrlKey`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PeerSource {
    pub(crate) parent_key: u64,
    pub(crate) peer_id: u32,
    /// The peer's `endpointId` as its parent lists it (a public key, never
    /// a credential); "" while unknown.
    pub(crate) endpoint: String,
    /// Its name as its parent lists it; "" for one that names a place on a
    /// network, which is never written.
    pub(crate) nickname: String,
    /// The selection: its libraries, by vpath.
    pub(crate) libraries: Vec<String>,
    /// The listener lets its files come through a parent's stream proxy
    /// that can't tell the peer they are copies (an older mStream).
    pub(crate) proxy_copies: bool,
    /// The settings its last listing was planned with: another, and the
    /// rows of the card can't stand for its entries.
    pub(crate) plan_key: u64,
    /// The object as read: the members this software doesn't know stay.
    raw: Kept,
}

impl PeerSource {
    fn object(&self) -> Value {
        let mut object = self.raw.0.clone();
        let nickname = if looks_like_address(&self.nickname) { "" } else { self.nickname.as_str() };
        let mut set = |name: &str, value: Value| {
            object.insert(name.to_string(), value);
        };
        set("peerOf", hex(self.parent_key).into());
        set("peerId", self.peer_id.into());
        set("endpointId", self.endpoint.as_str().into());
        set("nickname", nickname.into());
        set("libraries", self.libraries.clone().into());
        set("proxyCopies", self.proxy_copies.into());
        set("planKey", hex(self.plan_key).into());
        Value::Object(object)
    }

    /// A `sources` entry that names a peer: `peerOf` and `peerId`, and no
    /// `serverUrlKey`.
    fn read(raw: &Map<String, Value>) -> Option<PeerSource> {
        let parent_key = raw.get("peerOf").and_then(Value::as_str).and_then(from_hex)?;
        let peer_id = raw.get("peerId").and_then(Value::as_u64);
        let peer_id = peer_id.and_then(|id| u32::try_from(id).ok())?;
        if parent_key == 0 || peer_id == 0 {
            return None;
        }
        let text = |key: &str| raw.get(key).and_then(Value::as_str);
        let libraries = raw.get("libraries").and_then(Value::as_array).into_iter().flatten();
        Some(PeerSource {
            parent_key,
            peer_id,
            endpoint: text("endpointId").unwrap_or_default().to_string(),
            nickname: text("nickname").filter(|n| !looks_like_address(n)).unwrap_or("").into(),
            libraries: libraries.filter_map(Value::as_str).map(str::to_string).collect(),
            proxy_copies: raw.get("proxyCopies").and_then(Value::as_bool) == Some(true),
            plan_key: text("planKey").and_then(from_hex).unwrap_or(0),
            raw: Kept(raw.clone()),
        })
    }
}

/// The sync's settings in a card's state file. A member the file doesn't
/// have reads as section 6's default.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Settings {
    pub(crate) sources: Vec<Source>,
    /// The federation peers the card is filled from.
    pub(crate) peers: Vec<PeerSource>,
    pub(crate) layout: Layout,
    pub(crate) conversion: Conversion,
    /// Album covers: thumbnails, and a converted file's cover put back.
    pub(crate) covers: bool,
    pub(crate) auto_dj: bool,
    /// A card made for someone else gets no Auto DJ index: the model's
    /// licence is non-commercial share-alike (AUTODJ-INDEX.md 12.5).
    pub(crate) for_someone_else: bool,
    pub(crate) removal: Removal,
    /// Each album folder's art as its thumbnail was made from it: the
    /// folder's path hash → the art's key (2.12.1, step 10; [`art_key`]),
    /// [`FOLDER_IMAGE`] for a folder's image with no art named, or
    /// [`NO_ART`] for an album looked at with nothing to make one from.
    pub(crate) art: BTreeMap<u64, u64>,
    /// The members are written: the file had them, or a sync stored them.
    /// A set-up's state file has none.
    pub(crate) stored: bool,
    /// `conversion` and `autoDj` as read, their unknown members kept; and
    /// under `sources` the entries this software can't read (no key it
    /// knows), kept whole.
    raw: Kept,
}

/// Members a file held that this software doesn't read, carried into its
/// next write. They aren't what the settings are: two settings that differ
/// only in them are equal.
#[derive(Clone, Debug, Default)]
struct Kept(Map<String, Value>);

impl PartialEq for Kept {
    fn eq(&self, _: &Kept) -> bool {
        true
    }
}

/// Section 6's defaults, not stored.
impl Default for Settings {
    fn default() -> Settings {
        Settings {
            sources: Vec::new(),
            peers: Vec::new(),
            layout: Layout::Auto,
            conversion: Conversion::default(),
            covers: true,
            auto_dj: true,
            for_someone_else: false,
            removal: Removal::Mirror,
            art: BTreeMap::new(),
            stored: false,
            raw: Kept::default(),
        }
    }
}

impl Settings {
    /// Section 6's defaults, to be stored.
    pub(crate) fn defaults() -> Settings {
        Settings { stored: true, ..Settings::default() }
    }

    /// A folder's own, to be stored: each library in a folder of its name,
    /// so one added later never mixes with the first; nothing removed that
    /// the server drops, as a copy kept for safety shouldn't lose a file to
    /// a mistake made on the server; and none of a player's own (no
    /// thumbnails, no Auto DJ index). The conversion stays section 6's
    /// "only what the player can't play", which for a computer is nothing.
    pub(crate) fn folder() -> Settings {
        Settings {
            layout: Layout::Vpath,
            covers: false,
            auto_dj: false,
            removal: Removal::Never,
            ..Settings::defaults()
        }
    }

    /// The settings a state file's object holds; the defaults for each
    /// member it doesn't, and for a value this software doesn't read.
    fn read(object: &Map<String, Value>) -> Settings {
        let mut s = Settings::defaults();
        s.stored = SETTINGS.iter().any(|m| object.contains_key(*m));
        let word = |key: &str| object.get(key).and_then(Value::as_str);
        let sub = |key: &str| object.get(key).and_then(Value::as_object).cloned();
        let sub = |key: &str| sub(key).unwrap_or_default();
        s.layout = word("layout").and_then(Layout::of_word).unwrap_or_default();
        s.removal = match word("removal") {
            Some("never") => Removal::Never,
            _ => Removal::Mirror,
        };
        s.covers = object.get("covers").and_then(Value::as_bool).unwrap_or(true);
        let conversion = sub("conversion");
        let words = |key: &str| conversion.get(key).and_then(Value::as_str);
        let kbps = conversion.get("kbps").and_then(Value::as_u64);
        let kbps = kbps.and_then(|k| u32::try_from(k).ok());
        s.conversion = Conversion {
            convert: words("convert").and_then(Convert::of_word).unwrap_or_default(),
            codec: words("codec").and_then(|c| c.parse().ok()).unwrap_or(TransferCodec::Opus),
            bitrate: kbps.and_then(TransferBitrate::from_kbps).unwrap_or(TransferBitrate::K192),
        };
        let auto_dj = sub("autoDj");
        let flag = |key: &str| auto_dj.get(key).and_then(Value::as_bool);
        s.auto_dj = flag("on").unwrap_or(true);
        s.for_someone_else = flag("forSomeoneElse") == Some(true);
        s.raw.0.insert("conversion".into(), Value::Object(conversion));
        s.raw.0.insert("autoDj".into(), Value::Object(auto_dj));
        for (folder, key) in object.get("art").and_then(Value::as_object).into_iter().flatten() {
            if let (Some(folder), Some(key)) = (from_hex(folder), key.as_str().and_then(from_hex)) {
                s.art.insert(folder, key);
            }
        }
        let sources = object.get("sources").and_then(Value::as_array).into_iter().flatten();
        let mut others = Vec::new();
        for item in sources {
            let key = item.get("serverUrlKey").and_then(Value::as_str).and_then(from_hex);
            let peer = item.as_object().filter(|_| key.is_none()).and_then(PeerSource::read);
            if let Some(peer) = peer {
                s.peers.push(peer);
                continue;
            }
            let (Some(raw), Some(url_key)) = (item.as_object(), key) else {
                others.push(item.clone());
                continue;
            };
            let text = |key: &str| raw.get(key).and_then(Value::as_str);
            let strings = |key: &str| -> Vec<String> {
                let items = raw.get(key).and_then(Value::as_array).into_iter().flatten();
                items.filter_map(Value::as_str).map(str::to_string).collect()
            };
            let number = |key: &str| raw.get(key).and_then(Value::as_u64).unwrap_or(0);
            s.sources.push(Source {
                url_key,
                nickname: text("nickname").filter(|n| !looks_like_address(n)).unwrap_or("").into(),
                libraries: strings("libraries"),
                confirmed: strings("confirmed").iter().filter_map(|k| from_hex(k)).collect(),
                revision: text("revision").unwrap_or_default().to_string(),
                plan_key: text("planKey").and_then(from_hex).unwrap_or(0),
                full_read: number("fullRead"),
                runs: u32::try_from(number("runs")).unwrap_or(u32::MAX),
                failing: (raw.get("failing").and_then(Value::as_array).into_iter().flatten())
                    .filter_map(Failing::read)
                    .collect(),
                fault_run: raw.get("faultRun").and_then(Value::as_bool).unwrap_or(false),
                raw: Kept(raw.clone()),
            });
        }
        s.raw.0.insert("sources".into(), Value::Array(others));
        s
    }

    /// The source of a server, by its URL's key; made when there is none.
    pub(crate) fn source(&mut self, url_key: u64) -> &mut Source {
        match self.sources.iter().position(answers(url_key)) {
            Some(at) => &mut self.sources[at],
            None => {
                self.sources.push(Source { url_key, ..Source::default() });
                self.sources.last_mut().expect("just pushed")
            }
        }
    }

    /// The source of peer `peer_id` of the server known by any of
    /// `parent_keys` (its URL's key first, then its other ones); made under
    /// the first when there is none. Its parent's key is the first from now
    /// on, as the root's server takes the address it is read at.
    pub(crate) fn peer_source(&mut self, parent_keys: &[u64], peer_id: u32) -> &mut PeerSource {
        let first = parent_keys.first().copied().unwrap_or(0);
        let of = |p: &PeerSource| p.peer_id == peer_id && parent_keys.contains(&p.parent_key);
        let at = self.peers.iter().position(of);
        let at = match at {
            Some(at) => at,
            None => {
                self.peers.push(PeerSource { parent_key: first, peer_id, ..PeerSource::default() });
                self.peers.len() - 1
            }
        };
        let peer = &mut self.peers[at];
        peer.parent_key = first;
        peer
    }

    /// The server at `url_key`'s other keys: its source's own and those
    /// confirmed as it, the ones a card's server may have for it (2.11's
    /// key rule).
    pub(crate) fn keys(&self, url_key: u64) -> Vec<u64> {
        let Some(source) = self.sources.iter().find(|s| answers(url_key)(s)) else {
            return Vec::new();
        };
        let mut keys = Vec::new();
        for key in std::iter::once(source.url_key).chain(source.confirmed.iter().copied()) {
            if key != 0 && key != url_key && !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys
    }

    /// The listener says the server at `url_key` is the one at `other`:
    /// one source answers both from now on, `other`'s when there is one,
    /// which takes the keys of any source `url_key` had of its own (its
    /// selection and schedule give way to `other`'s).
    pub(crate) fn confirm(&mut self, url_key: u64, other: u64) {
        if self.sources.iter().all(|s| !answers(other)(s)) {
            let source = self.source(url_key);
            if !source.confirmed.contains(&other) {
                source.confirmed.push(other);
            }
            return;
        }
        let mut keys = vec![url_key];
        let mine = self.sources.iter().position(|s| answers(url_key)(s) && !answers(other)(s));
        if let Some(mine) = mine {
            let gone = self.sources.remove(mine);
            keys.push(gone.url_key);
            keys.extend(gone.confirmed);
        }
        let source = self.source(other);
        for key in keys {
            if key != 0 && key != source.url_key && !source.confirmed.contains(&key) {
                source.confirmed.push(key);
            }
        }
    }

    /// What a plan depends on beside the server's files, as a key: the
    /// selection, the layout, the conversion, and what the player plays. A
    /// 304 stands for the last whole listing only under the same key.
    /// `transcode`: what the server converts, when it does; a codec it makes
    /// at a lower bitrate than the setting's (MP3's 320k on a server that
    /// lists no such rate) is planned otherwise, so it counts too; and a
    /// server that converts nothing, whose files to convert are passed over
    /// ([`super::plan::Skip::NoTranscode`]): one that starts converting, or
    /// stops, is read whole once.
    pub(crate) fn plan_key(
        &self,
        libraries: &[String],
        device: &DeviceTxt,
        transcode: Option<&TranscodeInfo>,
    ) -> u64 {
        let c = self.conversion;
        let mut libraries = libraries.to_vec();
        libraries.sort();
        let mut text = format!(
            "{}\n{} {} {} {}\n{} {} {} {}",
            libraries.join("\u{1f}"),
            self.layout.word(),
            c.convert.word(),
            c.codec.as_str(),
            c.bitrate.as_str(),
            device.codecs,
            device.extensions,
            device.max_rate,
            device.max_channels,
        );
        for codec in [TransferCodec::Opus, TransferCodec::Mp3] {
            let made = transcode.map_or(c.bitrate, |t| t.best(codec, c.bitrate));
            if made != c.bitrate {
                text.push_str(&format!("\n{} {}", codec.as_str(), made.as_str()));
            }
        }
        if transcode.is_none() {
            text.push_str("\nno conversion");
        }
        super::contract::prim::fnv1a64(text.as_bytes())
    }

    /// The members as written, in schema 1's order; none for settings never
    /// stored.
    fn members(&self) -> Vec<(&'static str, Value)> {
        if !self.stored {
            return Vec::new();
        }
        let merged = |key: &str, fields: Vec<(&str, Value)>| {
            let old = self.raw.0.get(key).and_then(Value::as_object);
            let mut object = old.cloned().unwrap_or_default();
            for (name, value) in fields {
                object.insert(name.to_string(), value);
            }
            Value::Object(object)
        };
        let mut sources: Vec<Value> = self.sources.iter().map(Source::object).collect();
        sources.extend(self.peers.iter().map(PeerSource::object));
        if let Some(Value::Array(others)) = self.raw.0.get("sources") {
            sources.extend(others.iter().cloned());
        }
        let c = self.conversion;
        let conversion = merged(
            "conversion",
            vec![
                ("convert", c.convert.word().into()),
                ("codec", c.codec.as_str().into()),
                ("kbps", c.bitrate.kbps().into()),
            ],
        );
        let auto_dj = merged(
            "autoDj",
            vec![("on", self.auto_dj.into()), ("forSomeoneElse", self.for_someone_else.into())],
        );
        let removal = match self.removal {
            Removal::Mirror => "mirror",
            Removal::Never => "never",
        };
        let art = self.art.iter().map(|(f, k)| (hex(*f), hex(*k).into()));
        let art: Map<String, Value> = art.collect();
        vec![
            ("sources", Value::Array(sources)),
            ("layout", self.layout.word().into()),
            ("conversion", conversion),
            ("covers", self.covers.into()),
            ("autoDj", auto_dj),
            ("removal", removal.into()),
            ("art", Value::Object(art)),
        ]
    }
}

impl Source {
    fn object(&self) -> Value {
        let mut object = self.raw.0.clone();
        let nickname = if looks_like_address(&self.nickname) { "" } else { self.nickname.as_str() };
        let mut set = |name: &str, value: Value| {
            object.insert(name.to_string(), value);
        };
        set("serverUrlKey", hex(self.url_key).into());
        set("nickname", nickname.into());
        set("libraries", self.libraries.clone().into());
        set("confirmed", self.confirmed.iter().map(|k| hex(*k)).collect::<Vec<_>>().into());
        set("revision", self.revision.as_str().into());
        set("planKey", hex(self.plan_key).into());
        set("fullRead", self.full_read.into());
        set("runs", self.runs.into());
        match self.failing.is_empty() {
            true => drop(object.remove("failing")),
            false => set("failing", self.failing.iter().map(Failing::object).collect()),
        }
        match self.fault_run {
            false => drop(object.remove("faultRun")),
            true => drop(object.insert("faultRun".into(), true.into())),
        }
        Value::Object(object)
    }
}

/// A source answers a key: its own, or one confirmed as it.
fn answers(key: u64) -> impl Fn(&Source) -> bool {
    move |s| s.url_key == key || s.confirmed.contains(&key)
}

/// [`art_key`] of an album whose tracks name no art.
pub(crate) const NO_ART: u64 = 0;
/// Not a key [`art_key`] gives: the `art` entry of an album whose thumbnail
/// was made from its folder's image while mStream named no art.
pub(crate) const FOLDER_IMAGE: u64 = 1;

/// An album's art as the server names it: the key of its tracks' distinct
/// `album-art` names (mStream's cache names, which change with the image),
/// or [`NO_ART`]. The thumbnail is made again when it changes (2.12.1,
/// step 10).
pub(crate) fn art_key<'a>(names: impl IntoIterator<Item = &'a str>) -> u64 {
    let mut names: Vec<&str> = names.into_iter().filter(|n| !n.is_empty()).collect();
    names.sort_unstable();
    names.dedup();
    match names.is_empty() {
        true => NO_ART,
        false => super::contract::prim::fnv1a64(names.join("\n").as_bytes()).max(FOLDER_IMAGE + 1),
    }
}

// ── Copied cards ────────────────────────────────────────────────────────────

/// A sign that the card in the reader is a copy of another (2.10): one
/// identity on two cards. The listener's answer is a new identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Copied {
    /// The state file, this card id's own, was written on a volume of
    /// another serial: the card's files were copied onto this one.
    Serial { was: Serial, now: Serial },
    /// This computer saw the card id at this generation with another commit
    /// (`cards.json`): a byte-level clone, serial and all, that went its own
    /// way — or a backup of `/.mstream` put back.
    Diverged { generation: u32, seen: u64, now: u64 },
}

/// The first signal, compared at each run: the state file names the root's
/// card id and a serial of the kind read now (`now`), but another one. A
/// serial the OS didn't give, or of a kind the file doesn't name (a card
/// set up on Windows, read on a Mac), says nothing.
pub(crate) fn copied(state: &State, card_id: u64, now: Option<&Serial>) -> Option<Copied> {
    if card_id == 0 || state.card_id != card_id {
        return None;
    }
    let now = now?;
    let was = state.serial_like(now)?;
    (was != *now).then(|| Copied::Serial { was, now: now.clone() })
}

// ── What a private file may say ─────────────────────────────────────────────

/// Why a label isn't written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LabelFault {
    /// It names a place on a network (2.10's privacy rule).
    Address,
    /// A control character.
    Control,
    /// Longer than [`LABEL_CHARS`].
    Long,
}

impl LabelFault {
    /// The reason as one stable word, for the debug command and the tests.
    pub(crate) fn code(self) -> &'static str {
        match self {
            LabelFault::Address => "label-address",
            LabelFault::Control => "label-control",
            LabelFault::Long => "label-long",
        }
    }
}

/// A label the state file may hold, or why not.
pub(crate) fn label_fault(label: &str) -> Option<LabelFault> {
    if label.chars().any(char::is_control) {
        Some(LabelFault::Control)
    } else if label.chars().count() > LABEL_CHARS {
        Some(LabelFault::Long)
    } else if looks_like_address(label) {
        Some(LabelFault::Address)
    } else {
        None
    }
}

/// Text that names a place on a network: a URL, an IP address, `localhost`,
/// a lowercase host name with a domain (`music.example`), any name with a
/// port (`alex-box:3000`), or a user at a host (`alex@music.example`). Such text
/// is never written into a card's private files (2.10). The test is
/// word by word, so a label that only holds one in its middle is caught; a
/// name in capitals with a dot (`Mr.Big`) is a name, not a host.
pub(crate) fn looks_like_address(text: &str) -> bool {
    if text.contains("://") {
        return true;
    }
    let apart = |c: char| c.is_whitespace() || ",;()<>\"'".contains(c);
    let words = text.split(apart).map(|w| w.trim_end_matches(['.', '/']));
    words.filter(|w| !w.is_empty()).any(address_word)
}

fn address_word(word: &str) -> bool {
    if let Some((user, host)) = word.split_once('@')
        && !user.is_empty()
        && host_like(host)
    {
        return true;
    }
    if word.parse::<IpAddr>().is_ok() || word.parse::<SocketAddr>().is_ok() {
        return true;
    }
    let bracketed = word.strip_prefix('[').and_then(|w| w.strip_suffix(']'));
    bracketed.is_some_and(|w| w.parse::<Ipv6Addr>().is_ok()) || host_like(word)
}

/// `host[:port][/path]`: `localhost`, an IP address, a lowercase dotted
/// name whose last part is letters (a domain), or any name with a port.
fn host_like(word: &str) -> bool {
    let word = word.split('/').next().unwrap_or_default();
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let (host, port) = match word.rsplit_once(':') {
        Some((host, port)) if digits(port) => (host, true),
        _ => (word, false),
    };
    if host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok() {
        return true;
    }
    let parts: Vec<&str> = host.split('.').collect();
    let name = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    let part = |p: &&str| !p.is_empty() && p.bytes().all(name);
    if !parts.iter().all(part) {
        return false;
    }
    let last = parts.last().copied().unwrap_or_default();
    let tld = last.len() >= 2 && last.bytes().all(|b| b.is_ascii_alphabetic());
    let lower = !host.bytes().any(|b| b.is_ascii_uppercase());
    (parts.len() >= 2 && tld && lower) || port
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::card::volume::settle_private;

    fn read(bytes: &[u8]) -> Option<State> {
        State::of(&settle_private(Some(bytes), None, "state", STATE_VERSION))
    }

    #[test]
    fn a_state_file_is_written_as_2_12_7_reads_it_and_keeps_what_it_doesnt_know() {
        let fat = Serial::Fat(0x1A2B_3C4D);
        let mut state = State::new(0x5EED_C0DE_0A1B_2C3D, "Car", Some(&fat), 1_791_900_000);
        let text = String::from_utf8(state.text(1)).unwrap();
        let want = "{\n  \"format\": \"mstream-card-state\",\n  \"version\": 1,\n  \"seq\": 1,\n  \
                    \"cardId\": \"0x5EEDC0DE0A1B2C3D\",\n  \"label\": \"Car\",\n  \
                    \"volumeSerial\": \"1A2B-3C4D\",\n  \"created\": 1791900000\n}\n";
        assert_eq!(text, want);
        let back = read(text.as_bytes()).expect("valid");
        assert_eq!(back, State { seq: 1, ..state.clone() });

        // A newer software's members, at the top level, stay as they were;
        // a Mac's stand-in joins the FAT serial, which stays.
        let newer = r#"{"format": "mstream-card-state", "version": 1, "seq": 4, "cardId": "0x5eedc0de0a1b2c3d",
            "label": "Car \"A\"", "volumeSerial": "1A2B-3C4D", "created": 7,
            "sources": [{"serverUrlKey": "0xED901EA3EE763AC7", "nickname": "Home"}], "zz": null}"#;
        state = read(newer.as_bytes()).expect("valid");
        let read_back = (state.card_id, state.seq, state.label.as_str(), state.created);
        assert_eq!(read_back, (0x5EED_C0DE_0A1B_2C3D, 4, "Car \"A\"", 7));
        assert_eq!(state.keep.keys().collect::<Vec<_>>(), ["zz"]);
        let home = &state.settings.sources[0];
        assert_eq!((home.url_key, home.nickname.as_str()), (0xED90_1EA3_EE76_3AC7, "Home"));
        state.saw(Some(&Serial::Uuid("0F1E2D3C-4B5A-4968-8796-A5B4C3D2E1F0".into())));
        let again = read(&state.text(5)).expect("valid");
        assert_eq!(again.keep, state.keep);
        assert_eq!(again.fat_serial, Some(0x1A2B_3C4D));
        assert_eq!(again.uuid.as_deref(), Some("0F1E2D3C-4B5A-4968-8796-A5B4C3D2E1F0"));
        assert_eq!(again.label, "Car \"A\"");

        // The vectors' minimal files: a state with no identity yet.
        let bare = br#"{"format": "mstream-card-state", "version": 1, "seq": 3, "label": "Card A"}"#;
        let bare = read(bare).expect("valid");
        assert_eq!((bare.card_id, bare.label.as_str(), bare.fat_serial), (0, "Card A", None));
        assert!(read(br#"{"format": "mstream-card-state", "version": 1}"#).is_none(), "no seq: invalid");
        let hexes = ["0x00", "0Xff", "12", "0x", "0x1FFFFFFFFFFFFFFFF", "0x-1"].map(from_hex);
        assert_eq!(hexes, [Some(0), Some(255), None, None, None, None]);
    }

    #[test]
    fn a_folders_state_says_what_it_is_and_holds_a_folders_own_settings() {
        // No serial: a folder is held to no volume.
        let mut state = State::new(0x5EED_C0DE_0A1B_2C3D, "Library", None, 1_791_900_000);
        (state.folder, state.settings) = (true, Settings::folder());
        let text = String::from_utf8(state.text(1)).unwrap();
        assert!(text.contains("\"target\": \"folder\""), "{text}");
        assert!(!text.contains("volumeSerial") && !text.contains("volumeUuid"), "{text}");
        let back = read(text.as_bytes()).expect("valid");
        assert_eq!(back, State { seq: 1, ..state.clone() });
        let s = &back.settings;
        assert!(back.folder && s.stored && back.keep.is_empty());
        let own = (Layout::Vpath, Removal::Never, false, false);
        assert_eq!((s.layout, s.removal, s.covers, s.auto_dj), own);
        // Only what its reader can't play: nothing, for a computer.
        assert_eq!(s.conversion, Conversion::default());
        // A card's state says nothing of it.
        let card = State::new(1, "Car", None, 7);
        let text = String::from_utf8(card.text(1)).unwrap();
        assert!(!read(text.as_bytes()).unwrap().folder && !text.contains("target"));
        // A newer player's kind is neither: read as unknown, and kept.
        let other = br#"{"format": "mstream-card-state", "version": 1, "seq": 2, "target": "share"}"#;
        let other = read(other).expect("valid");
        assert!(!other.folder && other.other() && !card.other() && !back.other());
        assert!(String::from_utf8(other.text(3)).unwrap().contains("\"target\": \"share\""));
    }

    #[test]
    fn the_posted_marks_read_back_in_acks_order() {
        let fat = Serial::Fat(0x1A2B_3C4D);
        let mut state = State::new(9, "Car", Some(&fat), 1);
        let one = [0x00, 0x00, 0x5E, 0x00, 0x53, 0x01];
        let two = [0x00, 0x00, 0x5E, 0x00, 0x53, 0x02];
        let ack = |device_id, epoch, seq| Ack { device_id, epoch, seq };
        let (first, second) = (0x1122_3344_5566_7788, 0xF0E1_D2C3_B4A5_9687);
        state.plays = vec![ack(two, 1, 3), ack(one, second, 9), ack(one, first, 7)];
        let text = String::from_utf8(state.text(2)).unwrap();
        let line = r#"  "plays": [{"deviceId":"00005e005301","epoch":"0x1122334455667788","seq":7},"#;
        assert!(text.contains(line), "{text}");
        let back = read(text.as_bytes()).unwrap();
        state.plays.sort();
        assert_eq!(back.plays, state.plays);
        assert!(back.keep.is_empty());
        // None: no member. An entry that isn't one is left out; one device
        // and epoch twice, the higher seq.
        assert!(!String::from_utf8(State::new(9, "Car", None, 1).text(1)).unwrap().contains("plays"));
        let odd = r#"{"format": "mstream-card-state", "version": 1, "seq": 3, "plays": [
            {"deviceId": "00005E005301", "epoch": "0x07", "seq": 2},
            {"deviceId": "00005e005301", "epoch": "0x07", "seq": 5},
            {"deviceId": "00:00:5e:00:53:01", "epoch": "0x07", "seq": 1},
            {"deviceId": "00005e005301", "epoch": 7, "seq": 1},
            {"deviceId": "00005e005301", "epoch": "0x08", "seq": -1}]}"#;
        assert_eq!(read(odd.as_bytes()).unwrap().plays, [ack(one, 7, 5)]);
    }

    #[test]
    fn the_gift_ranges_read_back_beside_the_marks_and_an_older_file_has_none() {
        let mut state = State::new(9, "Car", None, 1);
        let one = [0x00, 0x00, 0x5E, 0x00, 0x53, 0x01];
        let ack = |device_id, epoch, seq| Ack { device_id, epoch, seq };
        let range = |from, to| GiftRange { device_id: one, epoch: 7, from, to };
        assert!(!String::from_utf8(state.text(1)).unwrap().contains("giftPlays"), "none: no member");
        state.plays = vec![ack(one, 7, 2)];
        state.gifts = vec![range(12, 14), range(5, 9)];
        let text = String::from_utf8(state.text(2)).unwrap();
        let line = concat!(
            r#"  "giftPlays": [{"deviceId":"00005e005301","epoch":"0x0000000000000007","from":5,"to":9},"#,
            r#"{"deviceId":"00005e005301","epoch":"0x0000000000000007","from":12,"to":14}]"#
        );
        assert!(text.contains(line), "{text}");
        let back = read(text.as_bytes()).unwrap();
        assert_eq!((back.plays, back.gifts), (vec![ack(one, 7, 2)], vec![range(5, 9), range(12, 14)]));
        assert!(back.keep.is_empty(), "a member it knows: {:?}", back.keep);
        let older = br#"{"format": "mstream-card-state", "version": 1, "seq": 3, "plays": []}"#;
        assert_eq!(read(older).unwrap().gifts, []);
        // A development build's ceiling is the range from 0 to it; a range
        // that touches or overlaps another of its device and epoch joins
        // it, one that doesn't stays apart; a malformed one is passed over.
        let odd = r#"{"format": "mstream-card-state", "version": 1, "seq": 3, "giftPlays": [
            {"deviceId": "00005e005301", "epoch": "0x07", "seq": 3},
            {"deviceId": "00005e005301", "epoch": "0x07", "from": 4, "to": 6},
            {"deviceId": "00005e005301", "epoch": "0x07", "from": 9, "to": 11},
            {"deviceId": "00005e005301", "epoch": "0x07", "from": 10, "to": 12},
            {"deviceId": "00005e005301", "epoch": "0x07", "from": 20, "to": 19},
            {"deviceId": "00005e005301", "epoch": "0x07", "from": 30}]}"#;
        assert_eq!(read(odd.as_bytes()).unwrap().gifts, [range(0, 6), range(9, 12)]);
        assert!(range(9, 12).holds(one, 7, 9) && range(9, 12).holds(one, 7, 12));
        assert!(!range(9, 12).holds(one, 7, 8) && !range(9, 12).holds(one, 8, 10));
    }

    #[test]
    fn a_root_whose_server_had_no_waveforms_reads_back() {
        let mut state = State::new(9, "Car", None, 1);
        assert!(!String::from_utf8(state.text(1)).unwrap().contains("wavesNone"), "None: no member");
        state.waves_none = Some(42);
        let text = String::from_utf8(state.text(2)).unwrap();
        assert!(text.contains("\"wavesNone\": 42"), "{text}");
        let back = read(text.as_bytes()).unwrap();
        assert_eq!(back.waves_none, Some(42));
        assert!(back.keep.is_empty(), "a member it knows: {:?}", back.keep);
        // A value that isn't a generation reads as none, and goes.
        let odd = r#"{"format": "mstream-card-state", "version": 1, "seq": 3, "wavesNone": "42"}"#;
        assert_eq!(read(odd.as_bytes()).unwrap().waves_none, None);

        // The runs that came to no ffmpeg: none is no member, and the same.
        assert!(!text.contains("wavesNoFfmpeg"), "0: no member");
        state.waves_no_ffmpeg = 2;
        let text = String::from_utf8(state.text(3)).unwrap();
        assert!(text.contains("\"wavesNoFfmpeg\": 2"), "{text}");
        let back = read(text.as_bytes()).unwrap();
        assert_eq!(back.waves_no_ffmpeg, 2);
        assert!(back.keep.is_empty(), "a member it knows: {:?}", back.keep);
        let odd = r#"{"format": "mstream-card-state", "version": 1, "seq": 3, "wavesNoFfmpeg": "2"}"#;
        assert_eq!(read(odd.as_bytes()).unwrap().waves_no_ffmpeg, 0);

        // The Auto DJ index owed: absent (an older file's) is not owed.
        assert!(!text.contains("autoDjOwed") && !back.autodj_owed);
        state.autodj_owed = true;
        let text = String::from_utf8(state.text(4)).unwrap();
        assert!(text.contains("\"autoDjOwed\": true"), "{text}");
        let back = read(text.as_bytes()).unwrap();
        assert!(back.autodj_owed && back.keep.is_empty(), "{:?}", back.keep);
    }

    #[test]
    fn the_syncs_settings_read_back_and_keep_what_they_dont_know() {
        // A set-up's state file stores no settings, and reads as the defaults.
        let fat = Serial::Fat(0x1A2B_3C4D);
        let set_up = State::new(9, "Car", Some(&fat), 1);
        let text = String::from_utf8(set_up.text(1)).unwrap();
        assert!(!text.contains("sources") && !text.contains("conversion"), "{text}");
        let read_back = read(text.as_bytes()).unwrap();
        assert!(!read_back.settings.stored);
        let s = read_back.settings;
        let defaults = (s.layout, s.conversion, s.covers, s.auto_dj, s.for_someone_else, s.removal);
        let section6 = (Layout::Auto, Conversion::default(), true, true, false, Removal::Mirror);
        assert_eq!(defaults, section6);

        // A sync's: every member, read back as written.
        let mut state = State::new(9, "Car", Some(&fat), 1);
        state.settings = Settings::defaults();
        let s = &mut state.settings;
        (s.layout, s.removal, s.covers, s.for_someone_else) = (Layout::Vpath, Removal::Never, false, true);
        s.conversion = Conversion {
            convert: Convert::Everything,
            codec: TransferCodec::Mp3,
            bitrate: TransferBitrate::K128,
        };
        s.art.insert(0xB1F7_E69F_BD46_6B59, 0x0123_4567_89AB_CDEF);
        let home = s.source(0xED90_1EA3_EE76_3AC7);
        home.nickname = "Home".into();
        home.libraries = vec!["Rock".into(), "Jazz".into()];
        (home.full_read, home.runs, home.plan_key) = (1_791_900_000, 3, 0x42);
        let bad = Failing { path: "Rock/A/01.flac".into(), modified: 1_790_000_000_123, size: 0, tries: 2 };
        home.failing = vec![bad];
        let peer = s.peer_source(&[0xED90_1EA3_EE76_3AC7], 3);
        (peer.endpoint, peer.nickname, peer.proxy_copies) = ("ab12".into(), "Attic".into(), true);
        peer.libraries = vec!["Folk".into()];
        let text = String::from_utf8(state.text(2)).unwrap();
        let again = read(text.as_bytes()).unwrap();
        assert_eq!(again.settings, state.settings, "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["sources"][1]["peerOf"], "0xED901EA3EE763AC7", "{text}");
        assert!(v["sources"][1].get("serverUrlKey").is_none(), "an older player keeps it whole");
        // The peer's source answers for its parent at another of its keys,
        // and takes that key from then on.
        let mut moved = again.settings.clone();
        assert_eq!(moved.peer_source(&[0x99, 0xED90_1EA3_EE76_3AC7], 3).nickname, "Attic");
        assert_eq!((moved.peers.len(), moved.peers[0].parent_key), (1, 0x99));
        assert_eq!(moved.peer_source(&[0x99], 4).libraries.len(), 0, "another peer, a new source");
        assert!(text.contains("\"0xB1F7E69FBD466B59\":\"0x0123456789ABCDEF\""), "{text}");
        assert_eq!(again.settings.sources[0].failing[0].tries, 2, "{text}");
        // No file failing: no member, the one read gone too.
        let mut mended = again.clone();
        mended.settings.sources[0].failing.clear();
        let mended = String::from_utf8(mended.text(3)).unwrap();
        assert!(!mended.contains("failing"), "{mended}");
        // Another address of the same server is the same source once confirmed.
        let mut s = again.settings.clone();
        s.sources[0].confirmed.push(0x77);
        assert_eq!(s.source(0x77).nickname, "Home");
        assert_eq!(s.sources.len(), 1);

        // A newer software's members, at the top and inside the settings'
        // objects, stay; a nickname that is an address is never written.
        let newer = r#"{"format": "mstream-card-state", "version": 1, "seq": 4, "cardId": "0x09",
            "label": "Car", "created": 1, "layout": "plain", "removal": "mirror",
            "conversion": {"convert": "everything", "codec": "opus", "kbps": 96, "dither": "tpdf"},
            "autoDj": {"on": false, "forSomeoneElse": false, "seed": 7},
            "sources": [{"serverUrlKey": "0x01", "nickname": "music.example:3000", "libraries": ["Rock"],
                         "peers": [3]}, {"nickname": "no key: no source"}],
            "art": {"0x02": "0x03", "bad": "0x04"}, "covers": true, "zz": 1}"#;
        let mut state = read(newer.as_bytes()).unwrap();
        let s = &state.settings;
        assert!(s.stored);
        assert_eq!((s.layout, s.conversion.bitrate, s.auto_dj), (Layout::Plain, TransferBitrate::K96, false));
        assert_eq!(s.sources.len(), 1);
        assert_eq!(s.sources[0].nickname, "", "an address is no nickname");
        assert_eq!(s.art, BTreeMap::from([(2, 3)]));
        state.settings.sources[0].nickname = "alex-box:3000".into();
        state.settings.conversion.bitrate = TransferBitrate::K64;
        let text = String::from_utf8(state.text(5)).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        let kept = (&v["conversion"]["dither"], &v["autoDj"]["seed"], &v["sources"][0]["peers"], &v["zz"]);
        assert_eq!(kept, (&"tpdf".into(), &7.into(), &serde_json::json!([3]), &1.into()), "{text}");
        assert_eq!(v["sources"][1]["nickname"], "no key: no source", "an entry it can't read, kept");
        assert!(!text.contains("music.example") && !text.contains("alex-box"), "{text}");
        assert_eq!(read(text.as_bytes()).unwrap().settings.conversion.bitrate, TransferBitrate::K64);

        // The plan's key follows the settings, the selection and the player.
        let device = DeviceTxt::defaults();
        let plain = Settings::defaults();
        let rock = vec!["Rock".to_string()];
        let old = TranscodeInfo::default();
        let key = plain.plan_key(&rock, &device, Some(&old));
        assert_eq!(key, plain.plan_key(&rock, &device, Some(&old)));
        // A server that converts nothing plans otherwise: its files to
        // convert are passed over.
        assert_ne!(key, plain.plan_key(&rock, &device, None), "no conversion");
        assert_eq!(plain.plan_key(&rock, &device, None), plain.plan_key(&rock, &device, None));
        assert_ne!(key, plain.plan_key(&["Jazz".to_string()], &device, Some(&old)));
        let mut opus = device.clone();
        opus.codecs = "mp3,flac,opus".into();
        assert_ne!(key, plain.plan_key(&rock, &opus, Some(&old)));
        let mut mp3 = plain.clone();
        mp3.conversion.codec = TransferCodec::Mp3;
        assert_ne!(key, mp3.plan_key(&rock, &device, Some(&old)));
        // MP3 at 320k: made at 192k by a server that lists no such rate, and
        // planned again once the server makes it.
        mp3.conversion.bitrate = TransferBitrate::K320;
        let lists = serde_json::json!({"codecs": {"mp3": {"bitrates": ["192k", "256k", "320k"]}}});
        let new: TranscodeInfo = serde_json::from_value(lists).unwrap();
        let at_192 = mp3.plan_key(&rock, &device, Some(&old));
        assert_ne!(at_192, mp3.plan_key(&rock, &device, Some(&new)));
        assert_eq!(mp3.plan_key(&rock, &device, Some(&new)), mp3.plan_key(&rock, &device, Some(&new)));

        assert_eq!(art_key(["b.jpg", "a.jpg", "b.jpg", ""]), art_key(["a.jpg", "b.jpg"]));
        assert_ne!(art_key(["a.jpg"]), art_key(["b.jpg"]));
        assert_eq!(art_key(Vec::<&str>::new()), NO_ART);
        assert!(art_key(["a.jpg"]) > FOLDER_IMAGE);
    }

    #[test]
    fn a_server_confirmed_at_another_address_is_one_source() {
        let mut s = Settings::defaults();
        s.source(0xA).libraries = vec!["Rock".into()];
        assert_eq!(s.keys(0xA), Vec::<u64>::new());
        // A second address, said to be the first's server: each answers
        // for the other.
        s.confirm(0xB, 0xA);
        assert_eq!((s.sources.len(), s.keys(0xB), s.keys(0xA)), (1, vec![0xA], vec![0xB]));
        assert_eq!(s.source(0xB).libraries, ["Rock"]);
        // A third that had a source of its own: its keys join the first's.
        s.source(0xC).libraries = vec!["Jazz".into()];
        s.sources[1].confirmed.push(0xD);
        s.confirm(0xC, 0xB);
        assert_eq!((s.sources.len(), s.keys(0xD)), (1, vec![0xA, 0xB, 0xC]));
        assert_eq!(s.source(0xC).libraries, ["Rock"]);
        // A card's server with no source on it: this address's source
        // takes its key.
        let mut fresh = Settings::defaults();
        fresh.confirm(0xE, 0xF);
        assert_eq!((fresh.sources[0].url_key, fresh.keys(0xE)), (0xE, vec![0xF]));
    }

    #[test]
    fn a_serial_of_the_same_kind_says_a_card_was_copied() {
        let fat = Serial::Fat(0x1A2B_3C4D);
        let state = State::new(9, "Car", Some(&fat), 1);
        assert_eq!(copied(&state, 9, Some(&fat)), None, "the card it was set up on");
        let other = Serial::Fat(0x5E6F_7A8B);
        let sign = Copied::Serial { was: fat.clone(), now: other.clone() };
        assert_eq!(copied(&state, 9, Some(&other)), Some(sign));
        // Another identity's state, no serial now, a kind the file doesn't
        // name: no signal.
        assert_eq!(copied(&state, 10, Some(&other)), None);
        assert_eq!(copied(&state, 9, None), None);
        let mac = Serial::Uuid("0F1E2D3C-4B5A-4968-8796-A5B4C3D2E1F0".into());
        assert_eq!(copied(&state, 9, Some(&mac)), None);
        let mut both = state.clone();
        both.saw(Some(&mac));
        let other_mac = Serial::Uuid("11111111-2222-4333-8444-555555555555".into());
        assert_eq!(copied(&both, 9, Some(&mac)), None);
        assert!(matches!(copied(&both, 9, Some(&other_mac)), Some(Copied::Serial { .. })));
        assert_eq!(copied(&both, 9, Some(&fat)), None, "the FAT serial is still the one it was");
    }

    #[test]
    fn a_label_that_names_a_place_on_a_network_is_never_written() {
        let addresses = [
            "http://music.example:3000",
            "Home (https://music.example/mstream)",
            "music.example",
            "alex-box.local",
            "my-server.example.org",
            "music.example:3000",
            "alex-box:3000",
            "192.0.2.20",
            "192.0.2.20:3000",
            "Car 198.51.100.7",
            "fe80::1",
            "[::1]:3000",
            "[2001:db8::1]",
            "localhost",
            "LOCALHOST:3000",
            "alex@music.example",
            "music.example/",
        ];
        for label in addresses {
            assert!(looks_like_address(label), "{label}");
            assert_eq!(label_fault(label), Some(LabelFault::Address), "{label}");
        }
        let names = [
            "Car music",
            "Rock & Jazz",
            "Mr.Big",
            "Vol. 2",
            "Mix 2024.1",
            "Alex's card",
            "Jazz/Blues",
            "Card 1 of 2",
            "",
            "Caf\u{E9} del Mar",
            "No. 5",
            "@home",
        ];
        for label in names {
            assert!(!looks_like_address(label), "{label}");
            assert_eq!(label_fault(label), None, "{label}");
        }
        assert_eq!(label_fault("Car\nmusic"), Some(LabelFault::Control));
        assert_eq!(label_fault(&"x".repeat(LABEL_CHARS)), None);
        assert_eq!(label_fault(&"x".repeat(LABEL_CHARS + 1)), Some(LabelFault::Long));
        assert_eq!(LabelFault::Address.code(), "label-address");
    }
}
