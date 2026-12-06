//! A card's set-up (the transfer plan's 2.13): what makes a FAT card in a
//! PC's reader one the transfer syncs, in three steps —
//! 1. `/music`, made when the card has none (2.8.1);
//! 2. the empty first commit, which mints the card's id (2.5.2): a tags
//!    file with no records whose folder table holds `/music` alone, and a
//!    final root naming it — the shape of the fixtures' golden
//!    `tags-00000001.bin` and `manifest-min.bin`, which the firmware repo's
//!    tools/synthtransfer.py shows the device takes;
//! 3. `state.json`, the card's identity and settings ([`state`]).
//!
//! Each step a card has already is left as it is: a card with a valid root
//! keeps its commit and its id, which are reported, and one whose state file
//! is its own keeps that too. A card that has all three is only looked at.
//! Every write is the engine's, in a session bound to the card (run.lock,
//! the identity triple); the listener's music and `/.player` are never
//! touched: a plan that would (a cut sync's leftovers to finish) stops the
//! set-up before it writes anything.
//!
//! **A copied card** (2.10) keeps the id of the card it was copied from.
//! Set-up says so — by the state file's volume serial ([`state::copied`]), and
//! for a byte-level clone, serial and all, by this computer's `cards.json`
//! ([`Cards::diverged`]) — and writes nothing more for it. A new identity is
//! the listener's answer ([`Ask::new_identity`]): a commit under a new card
//! id, then the state file rewritten for it, its settings kept.
//!
//! The listener's way in is the Card view and `device card <drive> setup`,
//! which wait for their UX contract; until then the hidden `device
//! card-setup` runs it ([`command`]).
//!
//! **A folder on one of this computer's drives** ([`Folder`]) is set up by
//! the same three steps, inside it: its state file says it is a folder's
//! ([`State::folder`]) and holds a folder's own settings from the start
//! ([`Settings::folder`]), and a set-up never makes a folder of a card's
//! files or a card of a folder's ([`sync::mixed_up`](super::sync::mixed_up)).
//! The hidden `device folder-setup` runs it ([`folder_command`]).

#[cfg(test)]
mod tests;

use std::io::Write;
use std::rc::Rc;

use serde_json::{Value, json};

use super::cards::Cards;
use super::dry::DryCard;
use super::engine::{
    Answers, Env, Event, Expect, Failed, Fetched, Fetcher, Guard, Hooks, Knobs, NoHooks, Session,
    Stop, WantedCard, WantedFile, serial_read,
};
use super::history::{self, History};
use super::state::{self, Copied, Settings, State, hex};
use super::sync::mixed_up;
use super::volume::folder::Folder;
use super::volume::{self, CardWrite, Found, Mounted, Refusal, Serial};

/// What the listener asks of a set-up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ask {
    /// Their name for the card: written with a state file this set-up
    /// makes, never over the card's own (a sync's settings change it).
    pub(crate) label: String,
    /// The answer to a copied card: an identity of its own.
    pub(crate) new_identity: bool,
}

/// What a set-up found, and what it did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SetUp {
    /// The card's root now.
    pub(crate) card_id: u64,
    pub(crate) generation: u32,
    pub(crate) commit_id: u64,
    pub(crate) label: String,
    /// The volume serial, as the OS reads it now.
    pub(crate) serial: Option<Serial>,
    pub(crate) made_music: bool,
    /// A commit made: the first, or a new identity's.
    pub(crate) committed: bool,
    pub(crate) wrote_state: bool,
    /// The card id a new identity replaced.
    pub(crate) was: Option<u64>,
    /// The signs of a copied card, as the card was before this set-up.
    pub(crate) copied: Vec<Copied>,
}

/// A source with no bytes: a set-up's plan fetches nothing.
struct NoBytes;

impl Fetcher for NoBytes {
    fn fetch(&mut self, _: &WantedFile, _: &mut dyn Write) -> Result<Fetched, Failed> {
        Err(Failed { why: "a set-up fetches nothing".into(), stop: true })
    }

    fn read_range(&mut self, _: &WantedFile, _: u64, _: usize) -> Result<Vec<u8>, Failed> {
        Err(Failed { why: "a set-up fetches nothing".into(), stop: true })
    }
}

/// `step` in an open session; a stop lets the card go (run.lock deleted,
/// unless the card is no longer the bound one).
fn step<'c, T>(
    mut session: Session<'c>,
    step: impl FnOnce(&mut Session<'c>) -> Result<T, Stop>,
) -> Result<(Session<'c>, T), Stop> {
    match step(&mut session) {
        Ok(done) => Ok((session, done)),
        Err(stop) => {
            session.close();
            Err(stop)
        }
    }
}

/// Sets up a card a volume layer accepted and the listener named, or says
/// what it is: see the module's note. `envs` gives each session its clock
/// and ids; `cards` is this computer's cache, brought up to date (the
/// caller saves it).
pub(crate) fn set_up(
    card: &dyn CardWrite,
    ask: &Ask,
    envs: &mut dyn FnMut() -> Env,
    cards: &mut Cards,
    events: &mut dyn FnMut(Event),
) -> Result<SetUp, Stop> {
    set_up_as(card, ask, &Expect::default(), envs, cards, events)
}

/// [`set_up`] of the card the listener picked: `picked` is what it was when
/// picked (the transfer worker's volume serial, and the root's card id
/// when it had one), and a card that is another now is written nothing
/// ([`Stop::DifferentCard`], or [`Stop::Pulled`] for one with no serial).
pub(crate) fn set_up_as(
    card: &dyn CardWrite,
    ask: &Ask,
    picked: &Expect,
    envs: &mut dyn FnMut() -> Env,
    cards: &mut Cards,
    events: &mut dyn FnMut(Event),
) -> Result<SetUp, Stop> {
    let label = ask.label.trim();
    if let Some(fault) = state::label_fault(label) {
        return Err(Stop::Refused(fault.code().into()));
    }
    // What the card has, read only: a card with everything is left alone.
    let seen = volume::inspect(card).map_err(|_| Stop::Pulled)?;
    if !seen.newer.is_empty() {
        return Err(Stop::Guard(Guard::Newer(seen.newer)));
    }
    let serial = serial_read(card, picked.serial.as_ref()).map_err(|_| Stop::Pulled)?;
    let root = seen.root.as_ref().map(|r| {
        let m = &r.manifest;
        (m.header.card_id, m.header.generation, m.commit_id)
    });
    let (card_id, generation, commit_id) = root.unwrap_or_default();
    picked.picked(serial.as_ref(), card_id, commit_id)?;
    let old = State::of(&seen.state);
    // What lies here is the other kind's: its state file says so, or a card's
    // does by saying nothing. Nothing is written to it.
    let folder = card.target().folder();
    if let Some(why) = old.as_ref().and_then(|s| mixed_up(s, folder)) {
        return Err(Stop::Refused(why.into()));
    }
    let own = old.as_ref().filter(|s| root.is_some() && s.card_id == card_id);
    let mut copied: Vec<Copied> = Vec::new();
    copied.extend(own.and_then(|s| state::copied(s, card_id, serial.as_ref())));
    if root.is_some() {
        copied.extend(cards.diverged(card_id, generation, commit_id));
    }
    let commit = root.is_none() || ask.new_identity;
    let restate = commit || own.is_none();
    let mut done = SetUp {
        card_id,
        generation,
        commit_id,
        label: own.map_or_else(String::new, |s| s.label.clone()),
        serial: serial.clone(),
        made_music: false,
        committed: false,
        wrote_state: false,
        was: None,
        copied,
    };

    let mut env = envs();
    let now = (env.now)();
    if seen.music.present && !restate {
        cards.saw(card_id, &done.label, now, generation, commit_id);
        return Ok(done);
    }
    let bound = |card_id, commit_id| Expect {
        serial: serial.clone(),
        card_id: Some(card_id),
        commit_id: Some(commit_id),
    };
    let (knobs, answers) = (Knobs::default(), Answers::default());
    let expect = bound(card_id, commit_id);
    let mut session = Session::open(card, &expect, knobs.clone(), &answers, env, &mut NoHooks, events)?;
    if commit {
        // The empty plan: on a card with no root its run is the first commit,
        // on a copied card's (new_card_id) a commit of the same files under a
        // new id. Any delete, write or adoption is a cut sync's to finish.
        let new_id = Answers { new_card_id: root.is_some(), ..Answers::default() };
        let empty = WantedCard::default();
        let plan;
        (session, plan) = step(session, |s| s.plan(&empty, &new_id, &mut NoBytes))?;
        if !plan.guards.is_empty() || plan.touches_music() {
            session.close();
            let why = "a cut sync's plan is on the card: a sync finishes it";
            return Err(Stop::Refused(why.into()));
        }
        (session, done.made_music) = step(session, Session::music_folder)?;
        let outcome = session.run(plan, &mut NoBytes, &mut NoHooks, events)?;
        if let Err(why) = outcome.verified {
            // The commit is made, the state file not (the next set-up writes
            // it): what the card was given is said all the same.
            let (id, commit) = (hex(outcome.card_id), hex(outcome.commit_id));
            let made = format!("card {id} committed generation {} as {commit}", outcome.generation);
            return Err(Stop::Refused(format!("{made}, but the card doesn't read back: {why}")));
        }
        done.was = root.map(|_| card_id).filter(|&was| was != outcome.card_id);
        done.committed = outcome.commit_id != commit_id;
        (done.card_id, done.generation, done.commit_id) =
            (outcome.card_id, outcome.generation, outcome.commit_id);
        // The state file in a session of its own, bound to that commit.
        let expect = bound(done.card_id, done.commit_id);
        session = Session::open(card, &expect, knobs, &answers, envs(), &mut NoHooks, events)?;
    } else {
        (session, done.made_music) = step(session, Session::music_folder)?;
    }
    if restate {
        // The card's own settings are kept under its new identity, the
        // serials it was written on not (they were the other card's); a card
        // with none gets the listener's label, and so does one whose label
        // this software may not write (an address put there by hand or by
        // another tool: 2.10).
        let mut state = match old {
            Some(old) => {
                let (fat_serial, uuid) = (None, None);
                State { card_id: done.card_id, created: now, fat_serial, uuid, ..old }
            }
            None => State::new(done.card_id, label, serial.as_ref(), now),
        };
        if state.label.is_empty() || state::label_fault(&state.label).is_some() {
            state.label = label.to_string();
        }
        // A folder says what it is from its first state file, and takes a
        // folder's own settings unless it has some stored already.
        if folder {
            state.folder = true;
            if !state.settings.stored {
                state.settings = Settings::folder();
            }
        }
        state.saw(serial.as_ref());
        let bytes = state.text(volume::next_seq(session.state().seq));
        (session, _) = step(session, |s| s.write_state(&bytes))?;
        (done.label, done.wrote_state) = (state.label, true);
    }
    session.close();
    cards.saw(done.card_id, &done.label, now, done.generation, done.commit_id);
    Ok(done)
}

/// The card's settings changed by `change` and written (the Card view's
/// Settings sheet, its Apply: the MP3 Player contract's clause 48) in a
/// session bound to the card: `state.json` alone, by 2.12.7's rule, and
/// nothing else on the card. Only a set-up card's: a root, and a state file
/// of its own. What it wrote.
///
/// A card for someone else made the listener's own again (clause 61): the
/// plays its log holds are of the time it was someone else's, and no look
/// after this could tell. They are settled unsent before the setting goes,
/// as a sync of such a card settles them ([`History::gift()`]): the marks
/// and the card's gift ranges taking them in are written with the
/// settings, so no computer's look maps them after, whatever its outbox
/// holds. A log that can't be read settles nothing, and the card stays as
/// it is.
pub(crate) fn store(
    card: &dyn CardWrite,
    change: &mut dyn FnMut(&mut State),
    plays: Rc<dyn history::Store>,
    envs: &mut dyn FnMut() -> Env,
    events: &mut dyn FnMut(Event),
) -> Result<State, Stop> {
    store_as(card, &Expect::default(), change, plays, envs, events)
}

/// [`store`] on the card the listener picked, as [`set_up_as`] checks it.
pub(crate) fn store_as(
    card: &dyn CardWrite,
    picked: &Expect,
    change: &mut dyn FnMut(&mut State),
    plays: Rc<dyn history::Store>,
    envs: &mut dyn FnMut() -> Env,
    events: &mut dyn FnMut(Event),
) -> Result<State, Stop> {
    let seen = volume::inspect(card).map_err(|_| Stop::Pulled)?;
    if !seen.newer.is_empty() {
        return Err(Stop::Guard(Guard::Newer(seen.newer)));
    }
    let not_set_up = || Stop::Refused("the card isn't set up for the transfer".into());
    let root = seen.root.as_ref().ok_or_else(not_set_up)?;
    let (card_id, commit_id) = (root.manifest.header.card_id, root.manifest.commit_id);
    let state = State::of(&seen.state).filter(|s| s.card_id == card_id);
    let mut state = state.ok_or_else(not_set_up)?;
    let serial = serial_read(card, picked.serial.as_ref()).map_err(|_| Stop::Pulled)?;
    picked.picked(serial.as_ref(), card_id, commit_id)?;
    let expect = Expect { serial, card_id: Some(card_id), commit_id: Some(commit_id) };
    let (knobs, answers) = (Knobs::default(), Answers::default());
    let (was_gift, posted) = (state.settings.for_someone_else, (card_id, state.plays.clone()));
    change(&mut state);
    let own_again = was_gift && !state.settings.for_someone_else;
    let ranges = state.gifts.clone();
    let gift = || History::new(plays, false, posted).gift(true).with_gift_ranges(ranges);
    let mut settled = own_again.then(gift);
    let mut none = NoHooks;
    let hooks: &mut dyn Hooks = match settled.as_mut() {
        Some(history) => history,
        None => &mut none,
    };
    let session = Session::open(card, &expect, knobs, &answers, envs(), hooks, events)?;
    if let Some(history) = &settled {
        if history.blind() {
            session.close();
            return Err(Stop::Refused(history::LOG_UNREAD.into()));
        }
        state.plays = history.marks();
        state.gifts = history.gift_ranges();
    }
    state.card_id = card_id;
    state.settings.stored = true;
    let bytes = state.text(volume::next_seq(session.state().seq));
    let (session, _) = step(session, |s| s.write_state(&bytes))?;
    session.close();
    state.seq = volume::next_seq(state.seq);
    Ok(state)
}

// ── The hidden command ──────────────────────────────────────────────────────

/// `device card-setup <volume> [--dry-run]`, undocumented: sets up the
/// card at `volume` (where it is mounted, `E:` or `/media/card`, or the
/// OS's name for it, `sdb1`), which must be one the volume layer accepts — a
/// refused volume, or one that isn't a card at all, is never opened. Prints
/// what the set-up found and did as JSON, the engine's events with it (on
/// stderr, before the reason, when it stopped); `cards.json` is brought up
/// to date. With `dry_run` the set-up runs on a [`DryCard`] and says what
/// it would have done: nothing reaches the card, and `cards.json` is left
/// as it is.
/// For the real-card checks: the listener's `device card <drive> setup`
/// waits for its UX contract. Exit 0; 1 when the set-up stopped; 2 when the
/// volume isn't one it may write, or the volumes can't be listed.
pub(crate) fn command(
    volume: &str,
    label: Option<&str>,
    new_identity: bool,
    dry_run: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let found = match volume::find() {
        Ok(found) => found,
        Err(e) => {
            let _ = writeln!(err, "mstream-player: the volumes can't be listed: {e}");
            return 2;
        }
    };
    let before = Cards::load();
    let mut cards = before.clone();
    let envs = &mut Env::system;
    let code = on(&found, volume, label, new_identity, dry_run, &mut cards, envs, out, err);
    if code == 0
        && !dry_run
        && let Err(e) = Cards::update(&mut |now| cards.rebase(&before, now))
    {
        let _ = writeln!(err, "mstream-player: {e}");
    }
    code
}

/// [`command`] on the volumes found. A dry run brings a copy of `cards` up
/// to date, not it.
#[allow(clippy::too_many_arguments)]
fn on(
    found: &[Found],
    named: &str,
    label: Option<&str>,
    new_identity: bool,
    dry_run: bool,
    cards: &mut Cards,
    envs: &mut dyn FnMut() -> Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let Some(found) = pick(found, named) else {
        let _ = writeln!(err, "mstream-player: {named} isn't a volume this computer lists");
        return 2;
    };
    let Some(card) = Mounted::of(found) else {
        let codes: Vec<&str> = found.refusals.iter().map(Refusal::code).collect();
        let _ = writeln!(err, "mstream-player: {named} is refused: {}", codes.join(", "));
        return 2;
    };
    // The volume's own label, when none is given.
    let label = label.map_or_else(|| found.volume.label.trim().to_string(), str::to_string);
    let ask = Ask { label, new_identity };
    run_on(&card, &ask, dry_run, cards, envs, out, err)
}

/// `device folder-setup <folder> [--dry-run]`, undocumented: makes the
/// folder at `folder`, on any drive of this computer, one the transfer
/// syncs for a computer to read (the module's note), and prints what
/// [`command`] prints. The folder itself is made when it isn't there and
/// the folder it is in is; a dry run makes nothing, and so needs it there.
/// Its label is its own name when none is given. Exit 0; 1 when the set-up
/// stopped; 2 when it can't be a folder the transfer syncs (the root of a
/// FAT volume, a file, a place that can't be made: [`Folder::open`]).
pub(crate) fn folder_command(
    folder: &str,
    label: Option<&str>,
    new_identity: bool,
    dry_run: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let path = std::path::Path::new(folder);
    if !dry_run
        && !path.exists()
        && let Err(e) = std::fs::create_dir(path)
    {
        let _ = writeln!(err, "mstream-player: {folder} can't be made: {e}");
        return 2;
    }
    let card = match Folder::open(path) {
        Ok(card) => card,
        Err(why) => {
            let _ = writeln!(err, "mstream-player: {why}");
            return 2;
        }
    };
    let own_name = || card.path().file_name().map(|n| n.to_string_lossy().trim().to_string());
    let label = label.map_or_else(|| own_name().unwrap_or_default(), str::to_string);
    let ask = Ask { label, new_identity };
    let before = Cards::load();
    let mut cards = before.clone();
    let code = run_on(&card, &ask, dry_run, &mut cards, &mut Env::system, out, err);
    if code == 0
        && !dry_run
        && let Err(e) = Cards::update(&mut |now| cards.rebase(&before, now))
    {
        let _ = writeln!(err, "mstream-player: {e}");
    }
    code
}

/// The set-up of [`command`] and [`folder_command`], on what either opened.
fn run_on(
    card: &dyn CardWrite,
    ask: &Ask,
    dry_run: bool,
    cards: &mut Cards,
    envs: &mut dyn FnMut() -> Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    // A dry run's writes stay in memory, where its second session reads
    // them back as the card would.
    let dry = DryCard::new(card);
    let target: &dyn CardWrite = if dry_run { &dry } else { card };
    let mut copy = cards.clone();
    let cards = if dry_run { &mut copy } else { cards };
    // What the engine says beside the three steps (a stale run.lock taken
    // over, another card's plan deleted) is said too: in the JSON, or before
    // the stop.
    let mut said = Vec::new();
    match set_up(target, ask, envs, cards, &mut |e| said.push(event_json(&e))) {
        Ok(done) => {
            let mut json = done_json(&done);
            json["dryRun"] = dry_run.into();
            json["events"] = Value::Array(said);
            let _ = writeln!(out, "{}", serde_json::to_string_pretty(&json).unwrap_or_default());
            0
        }
        Err(stop) => {
            for event in &said {
                let _ = writeln!(err, "mstream-player: {event}");
            }
            let _ = writeln!(err, "mstream-player: the set-up stopped: {stop}");
            1
        }
    }
}

/// The volume a command line names: by where it is mounted (`E:`, `E:\`,
/// `/media/card/`; any case on Windows), or by the OS's name for it.
pub(super) fn pick<'f>(found: &'f [Found], named: &str) -> Option<&'f Found> {
    let plain = |path: &str| {
        let path = path.trim_end_matches(['/', '\\']);
        if cfg!(windows) { path.to_ascii_lowercase() } else { path.to_string() }
    };
    let want = plain(named);
    let by_path = |f: &&Found| !want.is_empty() && plain(&f.volume.path.to_string_lossy()) == want;
    found.iter().find(by_path).or_else(|| found.iter().find(|f| f.volume.device == named))
}

fn done_json(done: &SetUp) -> Value {
    let copied: Vec<Value> = done
        .copied
        .iter()
        .map(|c| match c {
            Copied::Serial { was, now } => {
                json!({ "sign": "serial", "was": was.to_string(), "now": now.to_string() })
            }
            Copied::Diverged { generation, seen, now } => json!({
                "sign": "commit",
                "generation": generation,
                "seen": hex(*seen),
                "now": hex(*now),
            }),
        })
        .collect();
    json!({
        "cardId": hex(done.card_id),
        "generation": done.generation,
        "commitId": hex(done.commit_id),
        "label": done.label,
        "serial": done.serial.as_ref().map(Serial::to_string),
        "madeMusic": done.made_music,
        "committed": done.committed,
        "wroteState": done.wrote_state,
        "was": done.was.map(hex),
        "copied": copied,
    })
}

/// An engine event, as the command says it. A set-up's plan fetches,
/// writes and deletes nothing in `/music`, so the rest are only named.
fn event_json(event: &Event) -> Value {
    match event {
        Event::TookOver(note) => json!({ "event": "tookOver", "note": note }),
        Event::ForeignPlan(card_id) => json!({ "event": "foreignPlan", "cardId": hex(*card_id) }),
        Event::Committed { generation, last } => {
            json!({ "event": "committed", "generation": generation, "last": last })
        }
        other => json!({ "event": format!("{other:?}") }),
    }
}
