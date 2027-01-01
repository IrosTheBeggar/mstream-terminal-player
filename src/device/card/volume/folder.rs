//! A folder on one of this computer's drives, as a run's other target: the
//! library copied there as the server has it, for a computer to read. Any
//! drive will do, the system's and a fixed one among them: the drive-safety
//! rule ([`judge`](super::judge)) is the cards', and none of it is asked
//! here. What keeps a folder safe is the engine's own rule instead (2.11):
//! a run deletes and replaces only the files its ledger lists, so whatever
//! else lies in the folder stays the listener's.
//!
//! **What it holds** is a card's own layout, inside the folder: `music` for
//! the files and `.mstream` for the ledger, the plan and the settings, by
//! the same contract and so the same engine. What differs is who reads the
//! files ([`DeviceTxt::computer`](super::super::contract::device_txt::DeviceTxt::computer)):
//! no conversion for a player's sake, no folder depth to keep to, no track
//! cap, and each file dated as the server's is.
//!
//! **Where it may be:** any folder but the root of a FAT volume, which is
//! where a player's card keeps these same two folders. A folder there would
//! be read as a card by the MP3 Player tab, by `device card` and by every
//! older player, and synced by a player's rules. A folder on such a volume
//! is fine, and so is the root of any other.
//!
//! **Not a card in a reader:** it has no volume serial to be held to
//! ([`CardWrite::serial`] reads none), so it may be moved to another drive
//! and stay the same folder; a run is held to it by its `run.lock` and its
//! root's ids alone. Its stamps are the OS's own UTC times off a FAT volume
//! (no time zone to undo), and the FAT mount's own clock on one.

use std::io;
use std::path::{Path, PathBuf};

use super::{CardFile, CardFs, CardWrite, Clock, Found, Item, LockFile, Mounted, Serial, Space, Target};

/// Where a folder is, among the volumes the OS lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// Its volume is FAT (12, 16 or 32).
    pub(crate) fat: bool,
    /// It is that volume's own root.
    pub(crate) root: bool,
    /// How the OS dates its files ([`Clock`]).
    pub(crate) clock: Clock,
}

/// A path as the volumes' own are compared: no trailing separator, and on
/// Windows no case, one kind of separator and no `\\?\` before it.
fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    if !cfg!(windows) {
        return text.trim_end_matches('/').to_string();
    }
    let text = text.replace('/', "\\").to_ascii_lowercase();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    text.trim_end_matches('\\').to_string()
}

/// `folder` is `mount`, or below it (both [`plain`]).
fn within(folder: &str, mount: &str) -> bool {
    folder == mount || folder.strip_prefix(mount).is_some_and(|rest| rest.starts_with(['/', '\\']))
}

/// `folder`'s place among `found`: the volume mounted nearest above it. A
/// folder on no volume listed — on Linux and macOS only FAT volumes and the
/// volumes of card-shaped disks are — is on a drive that isn't FAT.
pub(crate) fn place(found: &[Found], folder: &Path) -> Place {
    let folder = plain(folder);
    let mounts = found.iter().map(|f| (plain(&f.volume.path), f));
    let above = mounts.filter(|(mount, _)| within(&folder, mount));
    match above.max_by_key(|(mount, _)| mount.len()) {
        Some((mount, f)) if f.volume.fs.fat() => {
            Place { fat: true, root: mount == folder, clock: f.volume.clock }
        }
        Some((mount, _)) => Place { fat: false, root: mount == folder, clock: Clock::Offset(0) },
        None => Place { fat: false, root: false, clock: Clock::Offset(0) },
    }
}

/// `path` whole, as this computer names it: on Linux and macOS with every
/// link in it followed, so it compares with the mount points the OS lists.
/// On Windows made absolute only: its volumes are named by their letters.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    if cfg!(windows) { std::path::absolute(path) } else { std::fs::canonicalize(path) }
}

/// The size, free space and block of the volume `path` is on, asked of the
/// OS now; None where it can't say.
pub(crate) fn space_at(path: &Path) -> Option<Space> {
    #[cfg(windows)]
    return super::windows::space_at(path);
    #[cfg(target_os = "linux")]
    return super::linux::space_at(&path.to_string_lossy());
    #[cfg(target_os = "macos")]
    return super::macos::space_at(&path.to_string_lossy());
    #[allow(unreachable_code)]
    {
        let _ = path;
        None
    }
}

/// A folder a run may write: see the module's note.
#[derive(Clone, Debug)]
pub(crate) struct Folder {
    files: Mounted,
    fat: bool,
}

impl Folder {
    /// The folder at `path`, which must be there, among this computer's
    /// volumes as the OS lists them now; or why it can't be one, in words
    /// for a command line.
    pub(crate) fn open(path: &Path) -> Result<Folder, String> {
        let found = super::find().map_err(|e| format!("the volumes can't be listed: {e}"))?;
        Folder::open_in(&found, path)
    }

    /// [`Folder::open`] among the volumes `found`, as the OS listed them
    /// just now.
    pub(crate) fn open_in(found: &[Found], path: &Path) -> Result<Folder, String> {
        let named = path.display();
        match std::fs::metadata(path) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(format!("{named} isn't a folder")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(format!("{named} isn't there")),
            Err(e) => return Err(format!("{named} can't be read: {e}")),
        }
        let root = resolve(path).map_err(|e| format!("{named} can't be read: {e}"))?;
        Folder::among(found, root)
    }

    /// [`Folder::open_in`] of `root`, whole as [`resolve`] gives it: where
    /// it may be, with no file of it read.
    pub(crate) fn among(found: &[Found], root: PathBuf) -> Result<Folder, String> {
        let at = place(found, &root);
        if at.fat && at.root {
            let why = "is a FAT volume's own root, where a player's card keeps its files";
            return Err(format!("{} {why}: name a folder on it", root.display()));
        }
        Ok(Folder { files: Mounted { root, clock: at.clock, folder: true }, fat: at.fat })
    }

    /// The folder itself made, in a folder that is there. On a Mac the twin
    /// it comes with goes, as the twin of any folder a run makes does
    /// ([`Twin`](super::macos::Twin)): left, it lay beside the folder, on the
    /// listener's drive and outside anything a run looks at.
    pub(crate) fn make(path: &Path) -> io::Result<()> {
        // Dropped once the folder is made.
        let _twin = super::macos::Twin::before("/", path);
        std::fs::create_dir(path)
    }

    /// Where it is, whole.
    pub(crate) fn path(&self) -> &Path {
        &self.files.root
    }

    /// Its volume's size and free space now ([`space_at`]).
    pub(crate) fn space(&self) -> Option<Space> {
        space_at(&self.files.root)
    }
}

impl CardFs for Folder {
    fn target(&self) -> Target {
        Target::Folder { fat: self.fat }
    }

    fn list(&self, dir: &str) -> io::Result<Vec<Item>> {
        self.files.list(dir)
    }

    fn stat(&self, path: &str) -> io::Result<Option<Item>> {
        self.files.stat(path)
    }

    fn read(&self, path: &str, max: usize) -> io::Result<Option<Vec<u8>>> {
        self.files.read(path, max)
    }

    fn read_at(&self, path: &str, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        self.files.read_at(path, offset, len)
    }
}

impl CardWrite for Folder {
    fn key(&self) -> String {
        self.files.key()
    }

    fn serial(&self) -> io::Result<Option<Serial>> {
        self.files.serial()
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn CardFile + '_>> {
        self.files.open(path)
    }

    fn open_read(&self, path: &str) -> io::Result<Box<dyn CardFile + '_>> {
        self.files.open_read(path)
    }

    fn create(&self, path: &str) -> io::Result<Box<dyn CardFile + '_>> {
        self.files.create(path)
    }

    fn delete(&self, path: &str) -> io::Result<()> {
        self.files.delete(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.files.rename(from, to)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.files.mkdir(path)
    }

    fn rmdir(&self, path: &str) -> io::Result<()> {
        self.files.rmdir(path)
    }

    fn lock_file(&self, path: &str) -> io::Result<Box<dyn LockFile + '_>> {
        self.files.lock_file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Bus, Disk, Fs, Table, Volume};
    use super::*;

    fn volume(path: &str, fs: Fs) -> Found {
        let volume = Volume {
            path: PathBuf::from(path),
            device: String::new(),
            fs,
            table: Table::Mbr,
            label: String::new(),
            serial: None,
            space: None,
            read_only: false,
            utf8: None,
            clock: Clock::Offset(3600),
        };
        let disk = Disk {
            id: String::new(),
            removable: true,
            bus: Bus::Usb,
            read_only: false,
            system: Vec::new(),
            others: Vec::new(),
        };
        Found::new(volume, disk)
    }

    /// A place of this OS's kind: `/media/card/…`, or `E:\…` on Windows.
    fn at(unix: &str) -> PathBuf {
        match cfg!(windows) {
            true => PathBuf::from(format!("E:{}", unix.replace('/', "\\"))),
            false => PathBuf::from(unix),
        }
    }

    #[test]
    fn a_folder_is_placed_on_the_volume_nearest_above_it() {
        let card = at("/media/card").to_string_lossy().to_string();
        let found = [volume(&card, Fs::Fat32)];
        // The volume's own root, however its path ends.
        let root = place(&found, &at("/media/card/"));
        assert_eq!(root, Place { fat: true, root: true, clock: Clock::Offset(3600) });
        // A folder on it: FAT's limits and the mount's clock, and no root.
        let below = place(&found, &at("/media/card/Library/Rock"));
        assert_eq!(below, Place { fat: true, root: false, clock: Clock::Offset(3600) });
        // A name that only starts as the mount's does is another place.
        let beside = place(&found, &at("/media/card2/Library"));
        assert_eq!(beside, Place { fat: false, root: false, clock: Clock::Offset(0) });
    }

    #[test]
    fn the_nearest_volume_wins_over_one_above_it() {
        let text = |path: &str| at(path).to_string_lossy().to_string();
        let (outer, inner) = (text("/mnt"), text("/mnt/usb"));
        let found = [volume(&outer, Fs::Fat32), volume(&inner, Fs::ExFat)];
        let on_inner = place(&found, &at("/mnt/usb/Library"));
        // exFAT is no FAT.
        assert_eq!(on_inner, Place { fat: false, root: false, clock: Clock::Offset(0) });
        assert!(place(&found, &at("/mnt/other")).fat, "the outer volume's own folders stay FAT");
        assert!(place(&found, &at("/mnt/usb")).root);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_volume_at_the_root_holds_every_folder() {
        let found = [volume("/", Fs::Other("ext4".into()))];
        let home = place(&found, Path::new("/home/me/Library"));
        assert_eq!(home, Place { fat: false, root: false, clock: Clock::Offset(0) });
        assert!(place(&found, Path::new("/")).root);
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_match_whatever_their_case_and_separators() {
        let found = [volume("E:\\", Fs::Fat32)];
        assert!(place(&found, Path::new("e:/library")).fat);
        assert!(place(&found, Path::new(r"\\?\E:\")).root);
        assert!(!place(&found, Path::new("F:\\library")).fat);
    }

    #[test]
    fn a_fat_volumes_root_is_refused_and_a_folder_on_it_is_not() {
        let card = at("/media/card");
        let found = [volume(&card.to_string_lossy(), Fs::Fat16)];
        let refused = Folder::among(&found, card.clone()).unwrap_err();
        assert!(refused.contains("a player's card"), "{refused}");
        let folder = Folder::among(&found, card.join("Library")).unwrap();
        assert_eq!(folder.target(), Target::Folder { fat: true });
        assert_eq!(folder.path(), card.join("Library"));
        // The root of a volume that is no FAT one is a folder like any other.
        let disk = at("/media/disk");
        let other = [volume(&disk.to_string_lossy(), Fs::Ntfs)];
        assert_eq!(Folder::among(&other, disk).unwrap().target(), Target::Folder { fat: false });
    }

    /// A scratch folder that goes with the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("mstream-folder-{tag}-{}", fastrand::u64(..)));
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(resolve(&dir).unwrap())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_folder_reads_no_serial_and_writes_inside_itself_alone() {
        let dir = Scratch::new("files");
        let folder = Folder::among(&[], dir.0.clone()).unwrap();
        assert_eq!(folder.serial().unwrap(), None, "no volume to be held to");
        folder.mkdir("/music").unwrap();
        let mut f = folder.create("/music/a.flac").unwrap();
        std::io::Write::write_all(&mut f, b"abc").unwrap();
        // Dated as the server's file is: 2001-09-09 01:46:40 UTC.
        f.set_modified(1_000_000_000_000).unwrap();
        f.sync().unwrap();
        drop(f);
        let item = folder.stat("/music/a.flac").unwrap().unwrap();
        assert_eq!((item.size, item.dir), (3, false));
        // Its stamp is that time in UTC, whatever zone this computer is in.
        let wall = crate::device::card::contract::fat::fat_wall(item.fat_time).unwrap();
        assert_eq!(wall, 1_000_000_000 - 315_532_800);
        assert!(dir.0.join("music").join("a.flac").is_file());
        // No card path leaves the folder.
        for out in ["/../x", "/music/../../x", "/music/./x"] {
            assert!(folder.create(out).is_err(), "{out}");
        }
        let a_file = Folder::open_in(&[], &dir.0.join("music").join("a.flac")).unwrap_err();
        assert!(a_file.contains("isn't a folder"), "{a_file}");
        assert!(Folder::open_in(&[], &dir.0.join("none")).unwrap_err().contains("isn't there"));
        assert_eq!(Folder::open_in(&[], &dir.0).unwrap().path(), dir.0);
    }

    #[test]
    fn a_folders_file_read_alone_is_opened_to_read_alone() {
        use std::io::{Read, Write};
        let dir = Scratch::new("read-alone");
        let folder = Folder::among(&[], dir.0.clone()).unwrap();
        folder.mkdir("/music").unwrap();
        std::fs::write(dir.0.join("music").join("a.flac"), b"the listener's").unwrap();
        // As a card's is: opened to write, a file on a Mac gets a twin.
        let mut file = folder.open_read("/music/a.flac").unwrap();
        let mut back = Vec::new();
        file.read_to_end(&mut back).unwrap();
        assert_eq!(back, b"the listener's");
        assert!(file.write_all(b"x").is_err(), "nothing is written through it");
    }

    #[test]
    fn the_folder_itself_is_made_in_a_folder_that_is_there() {
        let dir = Scratch::new("made");
        let library = dir.0.join("Library");
        // A `._` file the listener has there already is none of its doing.
        std::fs::write(dir.0.join("._Library"), b"theirs").unwrap();
        Folder::make(&library).unwrap();
        assert!(library.is_dir());
        assert_eq!(std::fs::read(dir.0.join("._Library")).unwrap(), b"theirs");
        assert_eq!(Folder::make(&library).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        let orphan = Folder::make(&dir.0.join("none").join("Library")).unwrap_err();
        assert_eq!(orphan.kind(), io::ErrorKind::NotFound, "never a folder's parents");
        assert_eq!(Folder::open_in(&[], &library).unwrap().path(), library);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_folder_lists_and_walks_names_no_fat_volume_holds() {
        let dir = Scratch::new("names");
        std::fs::create_dir_all(dir.0.join("music").join("AC:DC")).unwrap();
        std::fs::write(dir.0.join("music").join("AC:DC").join("a\\b.mp3"), b"x").unwrap();
        let folder = Folder::among(&[], dir.0.clone()).unwrap();
        let names: Vec<String> = folder.list("/music").unwrap().into_iter().map(|i| i.name).collect();
        assert_eq!(names, ["AC:DC"]);
        let inside = folder.list("/music/AC:DC").unwrap();
        assert_eq!(inside.len(), 1, "a folder the listener made is walked, not an error");
        assert_eq!(folder.read("/music/AC:DC/a\\b.mp3", 16).unwrap().as_deref(), Some(&b"x"[..]));
    }
}
