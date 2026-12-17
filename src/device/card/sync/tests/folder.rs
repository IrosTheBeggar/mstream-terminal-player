//! A folder on one of this computer's drives, synced end to end: the fake
//! mStream of [`super`], and a real folder under the system's temp folder,
//! on whatever file system that is (APFS, ext4 and NTFS on the three
//! runners), opened as the folder command opens one ([`Folder`]). What a
//! computer reads: every file as the server has it and dated as the
//! server's is, none of a player's own made, nothing removed unasked — and
//! never a card taken for a folder, or a folder for a card.

use super::*;
use crate::device::card::engine::Stop;
use crate::device::card::state::Layout;
use crate::device::card::volume::Target;

/// Rock's tracks on the fake server, and where a folder keeps them.
const ROCK: [&str; 4] = [
    "Rock/Artist A/Album B/01.mp3",
    "Rock/Artist A/Album B/02.flac",
    "Rock/Artist C/Album D/01.wav",
    "Rock/Artist C/Album D/02.opus",
];

/// A folder of the scratch's, set up as `device folder-setup` sets one up.
fn folder(scratch: &Scratch) -> Folder {
    let dir = scratch.0.join("Library");
    std::fs::create_dir_all(&dir).unwrap();
    let folder = Folder::among(&[], dir).expect("a folder on no listed volume");
    let ask = setup::Ask { label: "Library".into(), new_identity: false };
    let set_up = setup::set_up(&folder, &ask, &mut envs(), &mut Cards::default(), &mut |_| {});
    set_up.expect("a set-up folder");
    folder
}

/// One sync of `card` from the server at `base`, as [`sync_now`] makes one of
/// a card.
fn sync_folder(card: &dyn CardWrite, base: &str, ask: &Ask, envs: &mut dyn FnMut() -> Env) -> Synced {
    let client = Arc::new(Client::new(base).unwrap().with_token(Some("tok".into())));
    let (fed, space, plays) = (no_peers(), space(32 << 30), Rc::new(MemStore::default()));
    let mut cards = Cards::default();
    sync(card, space, client, Reached::Elsewhere, ask, &mut cards, plays, &fed, envs, &mut |_| {})
}

fn state_of(card: &dyn CardFs) -> State {
    State::of(&volume::inspect(card).expect("it lists").state).expect("a state file")
}

#[test]
fn a_folder_takes_every_file_as_the_server_has_it_dated_as_the_servers_is() {
    let scratch = Scratch::new("folder");
    let folder = folder(&scratch);
    let root = scratch.0.join("Library");
    // Its state file says what it is, with a folder's own settings, from
    // the set-up on.
    let state = state_of(&folder);
    let s = &state.settings;
    assert!(state.folder && s.stored);
    let own = (Layout::Vpath, Removal::Never, false, false);
    assert_eq!((s.layout, s.removal, s.covers, s.auto_dj), own);
    let text = std::fs::read_to_string(root.join(".mstream/state.json")).unwrap();
    assert!(text.contains(r#""target": "folder""#), "{text}");

    let (base, fake) = server();
    let mut envs = envs();
    let synced = sync_folder(&folder, &base, &rock(), &mut envs);
    let outcome = ran(&synced);
    assert_eq!(outcome.verified, Ok(()), "{:?}", synced.notes);
    assert_eq!((outcome.written, outcome.records, outcome.deleted), (4, 4, 0), "{:?}", outcome.report);
    let summary = synced.summary.as_ref().unwrap();
    assert_eq!((summary.fetches, summary.conversions, summary.skipped.len()), (4, 0, 0), "{summary:?}");

    // Each file is the server's own bytes under the server's own name, in
    // its library's folder, and dated as the server's file is.
    let lib = fake.lock().unwrap();
    for path in ROCK {
        let track = lib.tracks.iter().find(|t| t.path == path).unwrap();
        let on_disk = root.join("music").join(path);
        assert_eq!(std::fs::read(&on_disk).unwrap(), track.bytes, "{path}");
        let dated = std::fs::metadata(&on_disk).unwrap().modified().unwrap();
        let ms = dated.duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
        let listed = 1_790_000_000_000 + track.id;
        // Whole seconds at least: a FAT drive keeps no more of them.
        assert!((ms - listed).abs() < 2000, "{path}: dated {ms}, the server's {listed}");
    }
    // Nothing was converted, and nothing asked that only a player needs: no
    // file's codec, no cover, no index, no scores.
    let asked = lib.asked.clone();
    let any = |what: &str| asked.iter().any(|a| a.contains(what));
    for what in ["/transcode/", "/album-art/", "cover.jpg", "embeddings", "mood-scores", "waveform"] {
        assert!(!any(what), "{what} asked for: {asked:?}");
    }
    assert!(lib.batched.is_empty(), "no file's full metadata decides anything: {:?}", lib.batched);
    assert!(!any("Jazz/"), "the deselected library is never read");
    drop(lib);
    assert!(!root.join(".mstream/thumbs").exists(), "no thumbnail is a computer's");
    let seen = volume::inspect(&folder).unwrap();
    let tree = seen.root.as_ref().unwrap();
    assert!(tree.manifest.autodj.is_none() && tree.manifest.waves.is_none());
    assert_eq!(tree.manifest.roots, ["Rock"], "a library, a folder of its name");
    // The record of a format no player reads is the file's all the same.
    let records = &tree.tags.as_ref().unwrap().records;
    let paths: Vec<&str> = records.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, ROCK);
    let wav = records[2].ledger.as_ref().unwrap();
    assert_eq!((wav.server_path.as_str(), wav.converted_to), ("Rock/Artist C/Album D/01.wav", 0));
    let of_a_player = |n: &String| n.contains("device.txt") || n.contains("player");
    assert!(!synced.notes.iter().any(of_a_player), "{:?}", synced.notes);

    // The next sync finds nothing to do: the files' stamps and sizes are the
    // ledger's own, whatever zone this computer is in.
    let again = sync_folder(&folder, &base, &Ask::default(), &mut envs);
    let summary = again.summary.as_ref().unwrap();
    let found = (summary.listed, summary.fetches, summary.kept);
    assert_eq!(found, (Listed::NotModified, 0, 4), "{summary:?}");
    assert!(summary.report.edited.is_empty() && summary.report.gone.is_empty(), "{:?}", summary.report);
    assert_eq!(ran(&again).written, 0);
}

#[test]
fn a_dry_run_of_a_folder_plans_the_same_and_writes_nothing() {
    let scratch = Scratch::new("folder-dry");
    let folder = folder(&scratch);
    let (base, _fake) = server();
    let dry = Ask { dry_run: true, ..rock() };
    let synced = sync_folder(&folder, &base, &dry, &mut envs());
    assert!(matches!(synced.end, End::Dry), "{:?}", synced.end);
    let summary = synced.summary.as_ref().unwrap();
    assert_eq!((summary.fetches, summary.conversions), (4, 0), "a computer's plan, not a player's");
    assert!(summary.fit.is_some_and(|f| f.fits() && !f.over_cap() && f.cap == usize::MAX));
    let music = std::fs::read_dir(scratch.0.join("Library/music")).unwrap().count();
    assert_eq!(music, 0, "nothing reached the folder");
}

#[test]
fn a_folder_keeps_what_the_server_dropped_until_its_settings_say_to_mirror() {
    let scratch = Scratch::new("folder-keeps");
    let folder = folder(&scratch);
    let (base, fake) = server();
    let mut envs = envs();
    ran(&sync_folder(&folder, &base, &rock(), &mut envs));
    {
        let mut lib = fake.lock().unwrap();
        lib.tracks.retain(|t| !t.path.ends_with("02.opus"));
        lib.revision = "1:4:1790000000005:3".into();
    }
    let gone = scratch.0.join("Library/music/Rock/Artist C/Album D/02.opus");
    let synced = sync_folder(&folder, &base, &Ask::default(), &mut envs);
    let summary = synced.summary.as_ref().unwrap();
    assert!(summary.removals.is_empty() && summary.guards.is_empty(), "{summary:?}");
    assert_eq!(summary.report.kept.len(), 1, "{:?}", summary.report);
    assert_eq!((ran(&synced).deleted, gone.exists()), (0, true));

    // Told to mirror, it lets the file go, as a card does: at a whole read
    // of the server's list (an unchanged server's 304 stands for the ledger
    // as it is, the kept file among its rows).
    let change = Change { removal: Some(Removal::Mirror), ..Change::default() };
    let mirror = Ask { change, whole: true, ..Ask::default() };
    let synced = sync_folder(&folder, &base, &mirror, &mut envs);
    let outcome = ran(&synced);
    assert_eq!((outcome.deleted, outcome.records, gone.exists()), (1, 3, false), "{:?}", outcome.report);
    assert_eq!(state_of(&folder).settings.removal, Removal::Mirror);
    assert!(state_of(&folder).folder, "and stays a folder's through every write of its state");
}

#[test]
fn a_folder_and_a_card_are_never_taken_for_each_other() {
    let scratch = Scratch::new("folder-mixed");
    let (base, _fake) = server();
    // A folder's files, opened as a card (moved to a card's root by hand,
    // say): neither a card's sync nor its set-up touches them.
    let folder = folder(&scratch);
    ran(&sync_folder(&folder, &base, &rock(), &mut envs()));
    let as_card = FatSim::new(&scratch.0.join("Library"), SERIAL);
    assert_eq!(as_card.target(), Target::Card);
    let before = as_card.image();
    let synced = sync_now(&as_card, &base, &rock(), &mut envs()).0;
    let says = |end: &End, what: &str| {
        matches!(end, End::Halted(Halt::Refused(why)) if why.contains(what))
    };
    assert!(says(&synced.end, "folder-sync"), "{:?}", synced.end);
    let ask = setup::Ask { label: "Car".into(), new_identity: false };
    let set_up = setup::set_up(&as_card, &ask, &mut envs(), &mut Cards::default(), &mut |_| {});
    assert!(matches!(&set_up, Err(Stop::Refused(why)) if why.contains("folder-sync")), "{set_up:?}");
    assert_eq!(as_card.image(), before, "not a byte of it changed");

    // A card's files, opened as a folder: the same, the other way.
    let sim = card(&scratch);
    let before = sim.image();
    let as_folder = Folder::among(&[], scratch.0.join("card")).unwrap();
    let synced = sync_folder(&as_folder, &base, &rock(), &mut envs());
    assert!(says(&synced.end, "a player's card"), "{:?}", synced.end);
    let ask = setup::Ask { label: "Library".into(), new_identity: false };
    let set_up = setup::set_up(&as_folder, &ask, &mut envs(), &mut Cards::default(), &mut |_| {});
    assert!(matches!(&set_up, Err(Stop::Refused(why)) if why.contains("a player's card")), "{set_up:?}");
    assert_eq!(sim.image(), before, "not a byte of it changed");

    // A kind a newer player wrote is no one's to sync here, card or folder.
    let state = scratch.0.join("card/.mstream/state.json");
    let text = std::fs::read_to_string(&state).unwrap();
    let newer = text.replacen(r#""label""#, "\"target\": \"share\",\n  \"label\"", 1);
    std::fs::write(&state, newer).unwrap();
    assert!(says(&sync_now(&sim, &base, &rock(), &mut envs()).0.end, "a newer player's"));
    assert!(says(&sync_folder(&as_folder, &base, &rock(), &mut envs()).end, "a newer player's"));
}

#[test]
fn a_folder_not_set_up_is_sent_to_its_own_set_up() {
    let scratch = Scratch::new("folder-bare");
    let dir = scratch.0.join("Bare");
    std::fs::create_dir_all(&dir).unwrap();
    let bare = Folder::among(&[], dir).unwrap();
    let (base, _fake) = server();
    let synced = sync_folder(&bare, &base, &rock(), &mut envs());
    let refused = matches!(&synced.end, End::Halted(Halt::Refused(why)) if why.contains("folder-setup"));
    assert!(refused, "{:?}", synced.end);
}

#[test]
fn files_already_in_a_folder_stay_the_listeners_and_those_the_server_has_are_adopted_when_asked() {
    let scratch = Scratch::new("folder-own");
    let folder = folder(&scratch);
    let (base, fake) = server();
    let root = scratch.0.join("Library/music/Rock");
    // A copy of the library made by hand before the transfer: one file the
    // server has, byte for byte, and one of the listener's own.
    let mp3 = fake.lock().unwrap().tracks[0].bytes.clone();
    std::fs::create_dir_all(root.join("Artist A/Album B")).unwrap();
    std::fs::write(root.join("Artist A/Album B/01.mp3"), &mp3).unwrap();
    std::fs::write(root.join("Artist A/Album B/notes.txt"), b"mine").unwrap();
    // Unasked, a sync stops to ask: nothing is taken or written over.
    let synced = sync_folder(&folder, &base, &rock(), &mut envs());
    let End::Halted(Halt::Card(Stop::Unanswered(guards))) = &synced.end else { panic!("{:?}", synced.end) };
    assert!(matches!(guards[..], [Guard::Adopt(_)]), "{guards:?}");
    // Adopted, the file is the ledger's with no byte fetched; the listener's
    // own stays where it is.
    let adopt = Ask { answers: Answers { adopt: Some(true), ..Answers::default() }, ..rock() };
    let synced = sync_folder(&folder, &base, &adopt, &mut envs());
    let summary = synced.summary.as_ref().unwrap();
    assert_eq!((summary.adopted, summary.fetches), (1, 3), "{summary:?}");
    let outcome = ran(&synced);
    assert_eq!((outcome.written, outcome.records, outcome.verified.clone()), (3, 4, Ok(())));
    assert_eq!(std::fs::read(root.join("Artist A/Album B/notes.txt")).unwrap(), b"mine");
    assert_eq!(std::fs::read(root.join("Artist A/Album B/01.mp3")).unwrap(), mp3);
}
