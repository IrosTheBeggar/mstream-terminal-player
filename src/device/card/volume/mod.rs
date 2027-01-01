//! The cards in this computer's readers: which mounted volumes the transfer
//! may write, and why each other one is refused. A card reaches this player
//! only in a PC's reader (the Core2's USB is a serial bridge), so this is
//! where the transfer meets the OS: [`find`] asks it about its volumes and
//! holds each to the drive-safety rule, [`inspect`] reads what an accepted
//! card holds, and [`CardFs`] is a card as the device lists it. Nothing
//! here decides to write: [`CardWrite`] is the write half the engine's runs
//! drive, on a card [`find`] accepted and the listener picked, inside its
//! volume only ([`Mounted::host`]); which paths a run may touch is the
//! engine's to hold (2.11).
//!
//! **The rule** ([`judge`]) is one for every OS, once each OS has said what
//! it knows of a volume and its disk ([`linux`], [`windows`], [`macos`]):
//! - never one of the system's disks: one that holds the running system,
//!   its boot files or its swap ([`Disk::system`], each OS's own test);
//! - a card: removable media, or a disk on a USB, SD or MMC bus; never a
//!   fixed disk, and on a Mac never by "not internal" alone;
//! - a disk of its own: no other filesystem on it ([`Disk::others`]: a Pi's
//!   card in a reader holds its root filesystem beside the FAT one);
//! - what the player reads (the firmware repo's docs/METADATA.md 2.2):
//!   FAT32 or FAT16, on MBR or on no partition table; writable; and on
//!   Linux mounted so that names list as the card stores them (2.8.5).
//!
//! **A Mac's twins.** macOS marks what some programs write, and on a card
//! keeps the mark as a `._name` file beside each entry. A mounted card's
//! writes take their own away again ([`macos::Twin`]), and a file that is
//! only read is opened to read alone ([`CardWrite::open_read`]): opened to
//! write, it would get one.
//!
//! Every reason a volume fails is kept ([`Refusal`]), not only the first.
//! The words the listener reads are the UX contract's, still to come: until
//! then the reasons are codes, and the hidden `device card-probe` prints
//! them ([`probe`]).
//!
//! **A folder** ([`folder`]) is the other thing a run may write: a folder
//! the listener names on any drive, for a copy of the library a computer
//! reads. The rule above isn't asked about it and isn't changed by it: a
//! folder is opened by its own door ([`folder::Folder`]), never as a
//! [`Mounted`] card, and says what it is to the run ([`CardFs::target`]).

pub(crate) mod eject;
pub(crate) mod folder;
pub(crate) mod linux;
pub(crate) mod macos;
pub(crate) mod windows;

use std::collections::HashSet;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use serde_json::{Value, json};

use super::contract::device_txt::DeviceTxt;
use super::contract::fat::fat_from_wall;
use super::contract::msmf::{self, Election, Manifest, Pick};
use super::contract::mptg::{self, Tags};
use super::contract::{MAX_FILE, Why, container, mpdj, mpwf, mspd};
use super::names::{self, Listing};

/// A volume's filesystem, as the OS names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fs {
    Fat32,
    Fat16,
    Fat12,
    ExFat,
    Ntfs,
    /// Any other, by the OS's own name for it (`ext4`, `apfs`, `RAW`).
    Other(String),
}

impl Fs {
    /// A FAT volume of `clusters` clusters, as the player's FatFs reads it:
    /// by that count alone, up to 4,085 FAT12 and up to 65,525 FAT16 (ff.c's
    /// MAX_FAT12 and MAX_FAT16, which it gives as DOS's and Windows's).
    /// Microsoft's spec and Linux's vfat put each boundary one lower, so at
    /// those two counts the PC reads another width: 4,085 is FAT12 here and
    /// refused either way; at 65,525 Linux mounts only a FAT32 volume, which
    /// FatFs then finds no filesystem in, so that count is no width the
    /// player reads (2.2).
    pub(crate) fn fat_of_clusters(clusters: u64) -> Fs {
        match clusters {
            0..=4085 => Fs::Fat12,
            4086..65525 => Fs::Fat16,
            65525 => Fs::Other("FAT, 65,525 clusters".into()),
            _ => Fs::Fat32,
        }
    }

    pub(crate) fn name(&self) -> &str {
        match self {
            Fs::Fat32 => "FAT32",
            Fs::Fat16 => "FAT16",
            Fs::Fat12 => "FAT12",
            Fs::ExFat => "exFAT",
            Fs::Ntfs => "NTFS",
            Fs::Other(name) => name,
        }
    }

    /// The player's FatFs is built for FAT16 and FAT32 cards (2.2).
    fn player_reads(&self) -> bool {
        matches!(self, Fs::Fat32 | Fs::Fat16)
    }

    /// FAT of any width, the one the player reads none of among them
    /// ([`Fs::fat_of_clusters`]): its folders hold 65,536 entries at most
    /// and its stamps are local wall-clock time. exFAT and NTFS are neither.
    pub(crate) fn fat(&self) -> bool {
        match self {
            Fs::Fat32 | Fs::Fat16 | Fs::Fat12 => true,
            Fs::Other(name) => name.starts_with("FAT,"),
            Fs::ExFat | Fs::Ntfs => false,
        }
    }
}

/// How the disk is partitioned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Table {
    Mbr,
    Gpt,
    /// The filesystem fills the disk: no partition table at all.
    None,
    /// Another kind (Apple's, a BSD label), by the OS's name for it.
    Other(String),
    /// The OS didn't say (Linux without lsblk, or a query Windows refused):
    /// a sync may write, a format must not.
    Unknown,
}

impl Table {
    pub(crate) fn name(&self) -> &str {
        match self {
            Table::Mbr => "mbr",
            Table::Gpt => "gpt",
            Table::None => "none",
            Table::Other(name) => name,
            Table::Unknown => "unknown",
        }
    }
}

/// The bus a disk hangs on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Bus {
    Usb,
    Sd,
    /// An MMC host whose card didn't say what it is.
    Mmc,
    /// Soldered flash on an MMC host (Linux's `device/type` MMC): a board's
    /// own storage, not a card.
    Emmc,
    Ata,
    Nvme,
    Scsi,
    /// No hardware: a mapped, RAID or loop device, a disk image.
    Virtual,
    Other(String),
    Unknown,
}

impl Bus {
    /// The buses a card reader sits on: a USB reader, a laptop's SD slot.
    fn card(&self) -> bool {
        matches!(self, Bus::Usb | Bus::Sd | Bus::Mmc)
    }

    pub(crate) fn name(&self) -> &str {
        match self {
            Bus::Usb => "usb",
            Bus::Sd => "sd",
            Bus::Mmc => "mmc",
            Bus::Emmc => "emmc",
            Bus::Ata => "ata",
            Bus::Nvme => "nvme",
            Bus::Scsi => "scsi",
            Bus::Virtual => "virtual",
            Bus::Other(name) => name,
            Bus::Unknown => "unknown",
        }
    }
}

/// The whole disk a volume is on, as one volume's verdict sees it: `others`
/// leaves that volume out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Disk {
    /// The OS's name for it: `PhysicalDrive2`, `sda`, `disk4`.
    pub(crate) id: String,
    /// Removable media (Linux's `removable`, Windows's RemovableMedia, a
    /// Mac's RemovableMedia or Ejectable).
    pub(crate) removable: bool,
    pub(crate) bus: Bus,
    /// The medium is write-protected (a card's lock switch, as the reader
    /// reports it).
    pub(crate) read_only: bool,
    /// Why it is one of the system's disks, each as the OS showed it (`/`,
    /// `swap`, `the Windows volume C:\`); empty: it isn't.
    pub(crate) system: Vec<String>,
    /// The other filesystems on it besides this volume, each by where or
    /// what it is (`ext4 at /media/rootfs`, `NTFS D:\`, `sda2 (unknown)`).
    pub(crate) others: Vec<String>,
}

/// The FAT volume serial, or the stand-in a Mac gives instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Serial {
    /// The boot sector's 32-bit serial (Windows; Linux's vfat UUID).
    Fat(u32),
    /// macOS's volume UUID, derived from the serial by the OS: as good for
    /// telling cards apart, never equal to the other two's.
    Uuid(String),
}

impl std::fmt::Display for Serial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Serial::Fat(n) => write!(f, "{:04X}-{:04X}", n >> 16, n & 0xFFFF),
            Serial::Uuid(text) => f.write_str(text),
        }
    }
}

impl Serial {
    /// `ABCD-1234`, as Linux's vfat UUID spells the serial; any other text
    /// is kept as a stand-in.
    pub(crate) fn parse(text: &str) -> Serial {
        let bytes = text.as_bytes();
        let fat = bytes.len() == 9
            && bytes[4] == b'-'
            && bytes.iter().enumerate().all(|(i, b)| i == 4 || b.is_ascii_hexdigit());
        match fat {
            true => Serial::Fat(u32::from_str_radix(&text.replace('-', ""), 16).unwrap_or(0)),
            false => Serial::Uuid(text.to_string()),
        }
    }
}

/// How the OS turns a card's FAT stamps (local wall-clock time with no zone,
/// at 2 s) into the times it reports (docs/METADATA.md 2.3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Clock {
    /// Windows: with the time zone bias in force at the moment of the call,
    /// undone with that same bias (`FileTimeToLocalFileTime`).
    Bias,
    /// Linux: by a fixed offset, the mount's `time_offset=` or `tz=UTC`, else
    /// the kernel's `sys_tz`: seconds to add to UTC to get the stamp back.
    Offset(i64),
    /// macOS and others: the platform's local offset now; the skew rule and
    /// the fingerprint cover any error.
    Local,
}

/// Size, free space and the cluster, as the mounted volume reports them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Space {
    pub(crate) size: u64,
    pub(crate) free: u64,
    pub(crate) cluster: u32,
    pub(crate) clusters: u64,
}

/// A mounted volume, as the OS reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Volume {
    /// Where its files are: `E:\`, `/media/card`, `/Volumes/CARD`.
    pub(crate) path: PathBuf,
    /// The OS's name for the volume itself: `\\?\Volume{…}\`, `sdb1`,
    /// `disk4s1`.
    pub(crate) device: String,
    pub(crate) fs: Fs,
    pub(crate) table: Table,
    pub(crate) label: String,
    pub(crate) serial: Option<Serial>,
    pub(crate) space: Option<Space>,
    /// Mounted or flagged read-only.
    pub(crate) read_only: bool,
    /// Linux: the mount lists names in UTF-8 (`utf8`, `iocharset=utf8`);
    /// None where the OS always does.
    pub(crate) utf8: Option<bool>,
    pub(crate) clock: Clock,
}

/// Why a volume is not a card the transfer may write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// One of the system's disks ([`Disk::system`]).
    System(Vec<String>),
    /// A fixed disk: not removable media, and not on a USB, SD or MMC bus.
    Fixed,
    /// The disk holds other filesystems besides this one ([`Disk::others`]).
    Shared(Vec<String>),
    /// A filesystem the player doesn't read: exFAT, NTFS, FAT12, any other.
    Filesystem(Fs),
    /// Not MBR: the player's FatFs is built without GPT (2.2).
    Table(Table),
    ReadOnly,
    /// Linux: a FAT mount whose names don't list as the card stores them —
    /// vfat without `utf8` or `iocharset=utf8`, or msdos's short names
    /// (2.8.5: the software MUST refuse it, saying how to remount it).
    NotUtf8,
}

impl Refusal {
    /// The reason as one stable word, for the debug listing and the tests.
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Refusal::System(_) => "system-disk",
            Refusal::Fixed => "fixed-disk",
            Refusal::Shared(_) => "shared-disk",
            Refusal::Filesystem(Fs::ExFat) => "exfat",
            Refusal::Filesystem(Fs::Ntfs) => "ntfs",
            Refusal::Filesystem(Fs::Fat12) => "fat12",
            Refusal::Filesystem(_) => "filesystem",
            Refusal::Table(Table::Gpt) => "gpt",
            Refusal::Table(_) => "partition-table",
            Refusal::ReadOnly => "read-only",
            Refusal::NotUtf8 => "not-utf8",
        }
    }
}

/// The drive-safety rule: every reason the transfer may not write `volume`
/// on `disk`; none, and it is a card it may write once the listener picks
/// it. A partition table the OS didn't name passes: a sync writes files, not
/// the table (a format, which would, refuses it).
pub(crate) fn judge(disk: &Disk, volume: &Volume) -> Vec<Refusal> {
    let mut no = Vec::new();
    if !disk.system.is_empty() {
        no.push(Refusal::System(disk.system.clone()));
    }
    if !disk.removable && !disk.bus.card() {
        no.push(Refusal::Fixed);
    }
    if !disk.others.is_empty() {
        no.push(Refusal::Shared(disk.others.clone()));
    }
    if !volume.fs.player_reads() {
        no.push(Refusal::Filesystem(volume.fs.clone()));
    }
    if !matches!(volume.table, Table::Mbr | Table::None | Table::Unknown) {
        no.push(Refusal::Table(volume.table.clone()));
    }
    if volume.read_only || disk.read_only {
        no.push(Refusal::ReadOnly);
    }
    if volume.utf8 == Some(false) {
        no.push(Refusal::NotUtf8);
    }
    no
}

/// A volume [`find`] looked at, with its disk and its verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) volume: Volume,
    pub(crate) disk: Disk,
    /// [`judge`]'s answer: empty, a card the transfer may write.
    pub(crate) refusals: Vec<Refusal>,
}

impl Found {
    pub(crate) fn new(volume: Volume, disk: Disk) -> Found {
        let refusals = judge(&disk, &volume);
        Found { volume, disk, refusals }
    }

    pub(crate) fn accepted(&self) -> bool {
        self.refusals.is_empty()
    }
}

/// The mounted volumes a card could be, each judged: on Linux and macOS
/// every FAT volume and every volume of a card-shaped disk, on Windows every
/// drive letter of a removable or fixed drive. The cards the transfer may
/// write, and the rest with their reasons. Asked of the OS alone: no file on
/// any volume is opened (Windows looks for a page file's name at each
/// root). An OS this module has no probe for lists none: 2.8.5 lets the
/// software write only where a real-card check has shown that names list
/// as stored.
pub(crate) fn find() -> io::Result<Vec<Found>> {
    #[cfg(windows)]
    return windows::find();
    #[cfg(target_os = "linux")]
    return linux::find();
    #[cfg(target_os = "macos")]
    return macos::find();
    #[allow(unreachable_code)]
    Ok(Vec::new())
}

/// One entry of a card's directory, as the device would list it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    /// The name as the card stores it (2.8.5).
    pub(crate) name: String,
    pub(crate) dir: bool,
    pub(crate) size: u64,
    /// The raw FAT stamp, read back (2.3.4); 0 unknown.
    pub(crate) fat_time: u32,
}

/// What a run writes to, which says who reads the files it leaves: a
/// player, by the card's `device.txt`, or a computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A player's card: everything the contract says of one holds.
    Card,
    /// A folder on one of this computer's drives ([`folder::Folder`]): the
    /// library as the server has it, for a computer to read. `fat`: its
    /// volume is FAT, whose folders hold 65,536 entries at most.
    Folder { fat: bool },
}

impl Target {
    pub(crate) fn folder(self) -> bool {
        matches!(self, Target::Folder { .. })
    }
}

/// Who reads what a run leaves on `card`: its player, by its
/// `/.player/device.txt` or the no-file values (2.15); for a folder, a
/// computer ([`DeviceTxt::computer`]), whatever file lies there.
pub(crate) fn device_of(card: &dyn CardFs) -> io::Result<DeviceTxt> {
    match card.target() {
        Target::Card => Ok(DeviceTxt::read(card.read("/.player/device.txt", 64 * 1024)?.as_deref())),
        Target::Folder { fat } => Ok(DeviceTxt::computer(fat)),
    }
}

/// A card, read as the device reads it: paths are card paths (`/music/…`,
/// `/.mstream/manifest.bin`; `/` the volume's root), every name is listed as
/// the card stores it (2.8.5), every stamp as its raw FAT fields (2.3.4).
/// The read half; [`CardWrite`] is the write half a run drives.
pub(crate) trait CardFs {
    /// What this is: a card, unless it says otherwise.
    fn target(&self) -> Target {
        Target::Card
    }
    /// The entries of a folder, in no particular order.
    fn list(&self, dir: &str) -> io::Result<Vec<Item>>;
    /// One entry, None when there is none.
    fn stat(&self, path: &str) -> io::Result<Option<Item>>;
    /// A whole file, None when there is none or when it is longer than
    /// `max` (the kit treats such a file as absent unread: [`MAX_FILE`]).
    fn read(&self, path: &str, max: usize) -> io::Result<Option<Vec<u8>>>;
    /// `len` bytes from `offset`, fewer at the file's end (the
    /// fingerprint's head and tail: 2.3.5).
    fn read_at(&self, path: &str, offset: u64, len: usize) -> io::Result<Vec<u8>>;
}

/// A card [`find`] accepted, at its mount point.
#[derive(Clone, Debug)]
pub(crate) struct Mounted {
    root: PathBuf,
    clock: Clock,
    /// A folder's files ([`folder::Folder`], which alone makes one so): no
    /// card in a reader, so no volume serial to hold a run to, and names as
    /// this computer's own file systems spell them.
    folder: bool,
}

impl Mounted {
    /// The card of an accepted volume; None for a refused one, which the
    /// transfer never opens.
    pub(crate) fn of(found: &Found) -> Option<Mounted> {
        let (root, clock) = (found.volume.path.clone(), found.volume.clock);
        found.accepted().then_some(Mounted { root, clock, folder: false })
    }

    /// A card path's place on this computer: names only, each one that means
    /// itself here ([`plain_name`]; in a folder, [`host_name`]). The paths
    /// come from the card's own files (a ledger, a plan), so none of them,
    /// however made, leaves the volume or opens another file on it.
    fn host(&self, card: &str) -> io::Result<PathBuf> {
        let refused = || io::Error::new(io::ErrorKind::InvalidInput, "not a card path");
        let mut path = self.root.clone();
        for name in card.split('/').filter(|n| !n.is_empty()) {
            if !(plain_name(name) || self.folder && host_name(name)) {
                return Err(refused());
            }
            path.push(name);
        }
        // The same said of the whole: the path is still under the root.
        if path.starts_with(&self.root) { Ok(path) } else { Err(refused()) }
    }

    fn item(&self, name: String, meta: &std::fs::Metadata) -> Item {
        let fat_time = meta.modified().ok().map_or(0, |t| fat_of(self.clock, unix_seconds(t)));
        Item { name, dir: meta.is_dir(), size: if meta.is_dir() { 0 } else { meta.len() }, fat_time }
    }
}

impl CardFs for Mounted {
    fn list(&self, dir: &str) -> io::Result<Vec<Item>> {
        let mut items = Vec::new();
        for entry in std::fs::read_dir(self.host(dir)?)? {
            let entry = entry?;
            let name = stored_name(&entry.file_name());
            items.push(self.item(name, &entry.metadata()?));
        }
        Ok(items)
    }

    fn stat(&self, path: &str) -> io::Result<Option<Item>> {
        let host = self.host(path)?;
        let meta = match std::fs::metadata(&host) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let name = host.file_name().map_or_else(String::new, stored_name);
        Ok(Some(self.item(name, &meta)))
    }

    fn read(&self, path: &str, max: usize) -> io::Result<Option<Vec<u8>>> {
        let file = match std::fs::File::open(self.host(path)?) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if file.metadata()?.len() > max as u64 {
            return Ok(None);
        }
        // A byte past `max` says the file grew past it since its size was
        // read; `usize::MAX` (no cap) never wraps to a read of nothing.
        let mut bytes = Vec::new();
        file.take((max as u64).saturating_add(1)).read_to_end(&mut bytes)?;
        Ok((bytes.len() <= max).then_some(bytes))
    }

    fn read_at(&self, path: &str, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut file = std::fs::File::open(self.host(path)?)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::with_capacity(len);
        file.take(len as u64).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

// ── The write half (docs/METADATA.md 2.12) ──────────────────────────────────

/// A file on the card open to write, and to read back what was written.
pub(crate) trait CardFile: Read + Write + Seek {
    /// Its bytes flushed to the card (fsync): every file of 2.12 is whole on
    /// the card before anything names it or a rename moves it.
    fn sync(&mut self) -> io::Result<()>;
    fn set_len(&mut self, len: u64) -> io::Result<()>;
    /// The file dated `unix_ms`, once its last byte is written: the day the
    /// server's file was last changed, which a folder's copy keeps
    /// ([`Target::Folder`]). A card's files are dated when they were
    /// written, and a card that isn't a mounted one keeps its own clock.
    fn set_modified(&mut self, _unix_ms: u64) -> io::Result<()> {
        Ok(())
    }
}

impl CardFile for std::fs::File {
    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()
    }

    fn set_len(&mut self, len: u64) -> io::Result<()> {
        std::fs::File::set_len(self, len)
    }

    fn set_modified(&mut self, unix_ms: u64) -> io::Result<()> {
        std::fs::File::set_modified(self, UNIX_EPOCH + std::time::Duration::from_millis(unix_ms))
    }
}

/// `/.mstream/run.lock`, held open for a whole run (2.12.7): the OS's
/// advisory lock on its handle keeps a second run on this computer off the
/// card, and a pulled card shows up as a failed operation on it.
pub(crate) trait LockFile {
    /// The lock taken without waiting: false when another holds it.
    fn try_lock(&mut self) -> io::Result<bool>;
    /// What the file holds: a stale run's note, never trusted.
    fn read_all(&mut self) -> io::Result<Vec<u8>>;
    /// Its content replaced, and flushed to the card.
    fn replace(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// The handle still reaches the card.
    fn alive(&mut self) -> bool;
}

/// A card a run writes: the read half, and every write 2.12 makes, each on
/// a card path (`/music/…`, `/.mstream/…`). Names match as FAT matches
/// them, case-insensitively: a rename never replaces another file (the
/// software deletes first, then renames: 2.12.1), while a rename that only
/// changes a name's case is one file keeping its place.
pub(crate) trait CardWrite: CardFs {
    /// One text per volume: two runs on one card in this process share it.
    fn key(&self) -> String;
    /// A dry run's card, whose writes stay in memory: it takes no place in
    /// this process's hold on the card, as it takes no OS lock, so a dry
    /// run never keeps a real one off the card.
    fn dry(&self) -> bool {
        false
    }
    /// The volume serial as the OS reports it now (2.10): None for a volume
    /// that has none, an error when the OS couldn't be asked (a pulled card
    /// among the reasons), never "none" for that.
    fn serial(&self) -> io::Result<Option<Serial>>;
    /// A file there already, to read (and write) in place.
    fn open(&self, path: &str) -> io::Result<Box<dyn CardFile + '_>>;
    /// A file there already, to read alone: what a run asks for the files it
    /// only reads, the listener's own in `/music` among them. A mounted
    /// card opens it so, and nothing of the card changes ([`macos::Twin`]);
    /// any other card's is its [`CardWrite::open`].
    fn open_read(&self, path: &str) -> io::Result<Box<dyn CardFile + '_>> {
        self.open(path)
    }
    /// A new file, or one there emptied.
    fn create(&self, path: &str) -> io::Result<Box<dyn CardFile + '_>>;
    fn delete(&self, path: &str) -> io::Result<()>;
    /// A file to a name no other entry of its folder has (AlreadyExists
    /// otherwise), or to its own name in another case.
    fn rename(&self, from: &str, to: &str) -> io::Result<()>;
    /// A folder in a folder that is there.
    fn mkdir(&self, path: &str) -> io::Result<()>;
    /// An empty folder.
    fn rmdir(&self, path: &str) -> io::Result<()>;
    /// The lock file, opened or made, with nothing in it changed.
    fn lock_file(&self, path: &str) -> io::Result<Box<dyn LockFile + '_>>;
}

/// A file of a mounted card open to write, and the twin a Mac may have
/// given it ([`macos::Twin`]): the fields drop in this order, so the twin
/// goes once the handle is closed.
struct Tidy {
    file: std::fs::File,
    _twin: macos::Twin,
}

impl Tidy {
    /// The handle as a run gets it: the file alone where it has no twin to
    /// take away, which is every file off a Mac.
    fn of(file: std::fs::File, twin: macos::Twin) -> Box<dyn CardFile> {
        if twin.none() { Box::new(file) } else { Box::new(Tidy { file, _twin: twin }) }
    }
}

impl Read for Tidy {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Write for Tidy {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for Tidy {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

impl CardFile for Tidy {
    fn sync(&mut self) -> io::Result<()> {
        CardFile::sync(&mut self.file)
    }

    fn set_len(&mut self, len: u64) -> io::Result<()> {
        CardFile::set_len(&mut self.file, len)
    }

    // Every method goes on to the file, the ones a card file may leave
    // alone too: left to its default, this one dated no folder's file on a
    // Mac. A date set brings the twin back, and the close takes it away.
    fn set_modified(&mut self, unix_ms: u64) -> io::Result<()> {
        CardFile::set_modified(&mut self.file, unix_ms)
    }
}

/// [`LockFile`] on a mounted card: std's own advisory lock, `LockFileEx` on
/// Windows and `flock` elsewhere.
struct MountedLock {
    file: std::fs::File,
    /// Dropped after the handle, as [`Tidy`]'s is.
    _twin: macos::Twin,
}

impl LockFile for MountedLock {
    fn try_lock(&mut self) -> io::Result<bool> {
        match self.file.try_lock() {
            Ok(()) => Ok(true),
            Err(std::fs::TryLockError::WouldBlock) => Ok(false),
            Err(std::fs::TryLockError::Error(e)) => Err(e),
        }
    }

    fn read_all(&mut self) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.file.seek(SeekFrom::Start(0))?;
        (&mut self.file).take(64 * 1024).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn replace(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(bytes)?;
        self.file.sync_all()
    }

    fn alive(&mut self) -> bool {
        self.file.metadata().is_ok()
    }
}

impl Drop for MountedLock {
    /// The lock let go by hand, not left to the close: `flock`'s lock is the
    /// open file description's, and a process another thread is starting
    /// shares every descriptor until its exec. Closed meanwhile, the lock
    /// stayed held past the handle, and the next run found the card Busy.
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl CardWrite for Mounted {
    fn key(&self) -> String {
        self.root.display().to_string()
    }

    fn serial(&self) -> io::Result<Option<Serial>> {
        // A folder is held to its own files (run.lock, the root's ids), not
        // to the volume it is on: moved to another drive, it is the same
        // folder, and its place is no volume's mount point to ask about.
        if self.folder {
            return Ok(None);
        }
        #[cfg(windows)]
        return windows::serial(&self.root);
        #[cfg(target_os = "linux")]
        return linux::serial(&self.root.to_string_lossy());
        #[cfg(target_os = "macos")]
        return macos::serial(&self.root.to_string_lossy());
        #[allow(unreachable_code)]
        Ok(None)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn CardFile + '_>> {
        let host = self.host(path)?;
        let twin = macos::Twin::before(path, &host);
        Ok(Tidy::of(std::fs::File::options().read(true).write(true).open(host)?, twin))
    }

    fn open_read(&self, path: &str) -> io::Result<Box<dyn CardFile + '_>> {
        Ok(Box::new(std::fs::File::open(self.host(path)?)?))
    }

    fn create(&self, path: &str) -> io::Result<Box<dyn CardFile + '_>> {
        let host = self.host(path)?;
        let twin = macos::Twin::before(path, &host);
        let mut options = std::fs::File::options();
        options.read(true).write(true).create(true).truncate(true);
        Ok(Tidy::of(options.open(host)?, twin))
    }

    fn delete(&self, path: &str) -> io::Result<()> {
        std::fs::remove_file(self.host(path)?)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let (a, b) = (self.host(from)?, self.host(to)?);
        // The OS's own rename replaces a file there (MoveFileExW with
        // REPLACE_EXISTING; rename(2)), which on FAT isn't atomic: 2.12.1's
        // order is the engine's, and this refuses to replace anything.
        if !same_entry(from, to) && std::fs::symlink_metadata(&b).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "a file of that name is there"));
        }
        std::fs::rename(a, b)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        let host = self.host(path)?;
        // Dropped once the folder is made: the twin it came with goes.
        let _twin = macos::Twin::before(path, &host);
        std::fs::create_dir(host)
    }

    fn rmdir(&self, path: &str) -> io::Result<()> {
        std::fs::remove_dir(self.host(path)?)
    }

    fn lock_file(&self, path: &str) -> io::Result<Box<dyn LockFile + '_>> {
        let host = self.host(path)?;
        let twin = macos::Twin::before(path, &host);
        let mut options = std::fs::File::options();
        options.read(true).write(true).create(true).truncate(false);
        Ok(Box::new(MountedLock { file: options.open(host)?, _twin: twin }))
    }
}

/// Two card paths name one entry to FAT: every component alike by its
/// match key (2.8.3, step 6), so `ACME/x.mp3` is `Acme/x.mp3`.
pub(crate) fn same_entry(a: &str, b: &str) -> bool {
    let key = |p: &str| {
        p.split('/').filter(|n| !n.is_empty()).map(names::match_key).collect::<Vec<_>>()
    };
    key(a) == key(b)
}

/// A card path's component that [`Mounted::host`] may join: not `.` or `..`,
/// and no `\`, `:` or NUL. No FAT name holds those (2.8.3), and Windows reads
/// them as a separator, a drive, a share or a device (`C:`, `\\host`,
/// `\\.\PhysicalDrive0`), which a push puts in place of the volume's root.
/// On Windows also no name it opens as another: one ending in a dot or a
/// space opens the name without them, and a DOS device's name, alone or with
/// an extension (`CON`, `aux.mp3`; 2.8.3 step 6), opens the device on
/// Windows 10. Elsewhere those are names like any other.
fn plain_name(name: &str) -> bool {
    let plain = name != "." && name != ".." && !name.contains(['\\', ':', '\0']);
    plain && !(cfg!(windows) && win32_alias(name))
}

/// A name a folder's path may hold beside the plain ones: on Linux and
/// macOS a `\` or a `:` is a character like any other (a Mac's Finder shows
/// the `:` of `AC:DC` as a `/`), and a folder that was there before the
/// transfer may have files so named, which a run must be able to list and
/// leave alone. Never `.` or `..`, and no NUL. On Windows only the plain
/// names: what [`plain_name`] refuses there opens another file.
fn host_name(name: &str) -> bool {
    !cfg!(windows) && name != "." && name != ".." && !name.contains('\0')
}

/// A name Windows opens as another: see [`plain_name`].
fn win32_alias(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end_matches(' ').to_ascii_uppercase();
    let numbered = |port: &str| {
        let mut digit = stem.strip_prefix(port).unwrap_or_default().chars();
        matches!((digit.next(), digit.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
    };
    name.ends_with(['.', ' '])
        || ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || numbered("COM")
        || numbered("LPT")
}

/// A name as the OS listed it, brought back to the card's spelling (2.8.5)
/// by the path rules' one place for it ([`names::stored_name`], this OS's
/// [`Listing`]): Windows and a utf8 Linux mount list the stored long name
/// unchanged; macOS lists names decomposed, so they go back to NFC.
fn stored_name(listed: &std::ffi::OsStr) -> String {
    names::stored_name(&listed.to_string_lossy(), Listing::here()).into_owned()
}

/// Seconds since 1970 of a time the OS reported (negative before).
fn unix_seconds(t: std::time::SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs_f64().ceil() as i64),
    }
}

/// 1980-01-01 00:00 in seconds since 1970: FAT's epoch.
const FAT_EPOCH: i64 = 315_532_800;

/// The raw FAT stamp of a file the OS dates `utc` (Unix seconds), undone as
/// `clock` says this OS made it (2.3.4).
fn fat_of(clock: Clock, utc: i64) -> u32 {
    let wall = match clock {
        Clock::Offset(offset) => utc + offset,
        Clock::Bias => windows::local_wall(utc),
        Clock::Local => utc + macos::local_offset(),
    };
    fat_from_wall(wall - FAT_EPOCH)
}

/// What an accepted card holds, read with the contract kit and changed
/// nothing: a look that only reads takes the same winners a run would and
/// finishes none of their renames (2.12.7).
#[derive(Clone, Debug)]
pub(crate) struct Inspection {
    /// The root that counts (2.5.4); None, the card has no transfer data.
    pub(crate) root: Option<Root>,
    /// The contract and private files whose major or version this software
    /// doesn't know (2.4.5, 2.12.7): it must write nothing to this card.
    pub(crate) newer: Vec<String>,
    /// A cut run's plan (2.12.5): `pending.bin`, or a valid `pending.tmp`
    /// when it wins.
    pub(crate) pending: Option<mspd::Plan>,
    /// `state.json` (the card's settings) and `resume.json`, each by its read
    /// rule (2.12.7).
    pub(crate) state: Private,
    pub(crate) resume: Private,
    /// `/.player/device.txt`, or its no-file values (2.15).
    pub(crate) device: DeviceTxt,
    pub(crate) music: Music,
}

/// The root that counts, and the companions it names (2.5.3, 2.5.4).
#[derive(Clone, Debug)]
pub(crate) struct Root {
    /// `manifest.bin` or `manifest.tmp`.
    pub(crate) file: &'static str,
    /// Both valid and one commit seen twice: a rename may have been cut, and
    /// a run stops for a disk check (2.12.1, step 3).
    pub(crate) twice: bool,
    pub(crate) manifest: Manifest,
    /// The tags file it names, or why it is absent: a companion that fails
    /// is absent, and the root stays valid (2.5.3).
    pub(crate) tags: Result<Tags, Why>,
    /// Its Auto DJ index's verdict, when it names one.
    pub(crate) autodj: Option<Result<(), Why>>,
    /// Its waveform index's verdict, when it names one: the file opens and
    /// matches its row (WAVEFORM-INDEX.md 7.2). A slot's own CRC is no part of
    /// it: a bad slot costs only that slot (7.3).
    pub(crate) waves: Option<Result<(), Why>>,
}

/// A private file of 2.12.7 as its read rule settles it, read only.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Private {
    /// The file that counts: `X.json`, or `X.new` when it wins; None when
    /// neither is valid. Or the file of a `version` this software doesn't
    /// know, which stops it: then nothing of either is read.
    pub(crate) file: Option<String>,
    /// The winner, a JSON object of its own `format`.
    pub(crate) value: Option<Value>,
    pub(crate) seq: u64,
    /// That file's version.
    pub(crate) version: u64,
    /// Both files there and byte-equal: one write seen twice; a run stops
    /// for a disk check.
    pub(crate) twice: bool,
}

/// `/music` in numbers: what the walk would list, and how much of it the
/// committed ledger doesn't (2.11: on a card with no ledger, all of it is
/// the listener's).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Music {
    pub(crate) present: bool,
    pub(crate) folders: u32,
    pub(crate) files: u32,
    /// The files whose extension the device lists as audio (2.15).
    pub(crate) audio: u32,
    pub(crate) audio_bytes: u64,
    /// The audio files no ledger row lists.
    pub(crate) unlisted: u32,
    pub(crate) unlisted_bytes: u64,
}

/// The schema majors of the private files this software reads (2.12.7).
pub(crate) const STATE_VERSION: u64 = 1;
pub(crate) const RESUME_VERSION: u64 = 1;

/// The deepest folder the music summary walks into: the device lists 8
/// levels, so this only bounds a card made strangely.
const WALK_DEPTH: usize = 32;

/// Reads an accepted card's state: what a run's steps 1 and 2 would settle
/// on, read only (2.5.4, 2.12.1, 2.12.5, 2.12.7), `/.player/device.txt`
/// (2.15), and `/music` in numbers. A file that can't be read is absent, as
/// for the device; an error listing the root is the card's (pulled, say).
pub(crate) fn inspect(card: &dyn CardFs) -> io::Result<Inspection> {
    let names: Vec<String> = match card.list("/.mstream") {
        Ok(items) => items.into_iter().filter(|i| !i.dir).map(|i| i.name).collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let read = |name: &str| card.read(&format!("/.mstream/{name}"), MAX_FILE).ok().flatten();
    let start = |name: &str| head_of(card, &format!("/.mstream/{name}")).ok().flatten();
    let head = |name: &str| card.read_at(&format!("/.mstream/{name}"), 0, 6);
    let mut newer: Vec<String> = names
        .iter()
        .filter(|n| contract_named(n) && head(n).is_ok_and(|h| container::unknown_major(&h)))
        .cloned()
        .collect();
    newer.sort();
    let root = settle_root(&read, &start);
    let pending = settle_pending(&read);
    if pending.as_ref().is_some_and(|p| p.stops_software()) {
        newer.push("pending.bin".into());
    }
    let private = |x: &str, known: u64| {
        let (json, new) = (read(&format!("{x}.json")), read(&format!("{x}.new")));
        settle_private(json.as_deref(), new.as_deref(), x, known)
    };
    let (state, resume) = (private("state", STATE_VERSION), private("resume", RESUME_VERSION));
    for (private, known) in [(&state, STATE_VERSION), (&resume, RESUME_VERSION)] {
        if let Some(file) = private.file.as_ref().filter(|_| private.version != known) {
            newer.push(file.clone());
        }
    }
    // A file that can't be read is absent, as for the device.
    let device = device_of(card).unwrap_or_else(|_| DeviceTxt::read(None));
    let listed: HashSet<&str> = match root.as_ref().map(|r| &r.tags) {
        Some(Ok(tags)) => {
            tags.records.iter().filter(|e| e.ledger.is_some()).map(|e| e.path.as_str()).collect()
        }
        _ => HashSet::new(),
    };
    let music = summarize_music(card, &device, &listed)?;
    Ok(Inspection { root, newer, pending, state, resume, device, music })
}

/// The names 2.4.5's check reads: `manifest.*` and `pending.*` (`.bin`,
/// `.tmp`), `tags-*.bin`, `autodj-*.bin`, `waves-*.bin`.
pub(crate) fn contract_named(name: &str) -> bool {
    let companion = ["tags-", "autodj-", "waves-"].iter().any(|stem| name.starts_with(stem));
    matches!(name, "manifest.bin" | "manifest.tmp" | "pending.bin" | "pending.tmp")
        || companion && name.ends_with(".bin")
}

/// A waveform index's first bytes and its length ([`mpwf::open_head`]).
pub(crate) type Head = (Vec<u8>, u64);

/// A waveform index's [`Head`], None when it isn't there. A bad sector among the
/// slots those bytes run into isn't the frame's: the frame is read alone then,
/// all a valid file needs of them, as the device reads it (WAVEFORM-INDEX.md
/// 8.3).
pub(crate) fn head_of(card: &dyn CardFs, path: &str) -> io::Result<Option<Head>> {
    let Some(item) = card.stat(path)?.filter(|i| !i.dir) else { return Ok(None) };
    let head = card.read_at(path, 0, mpwf::HEAD_BYTES);
    let head = head.or_else(|_| card.read_at(path, 0, mpwf::FIRST_SLOT as usize))?;
    Ok(Some((head, item.size)))
}

/// The card id of the card's root, by its manifests alone (2.5.4's
/// election, no companion read): None for a card with no root.
///
/// It may be asked of a card a run is writing: the worker asks it of a
/// card whose serial came late, its sync under way. A commit deletes
/// `manifest.bin` and renames `manifest.tmp` onto it (2.12.1), so a read of
/// the one and then of the other can fall on either side of the rename
/// and find neither, on a card that had a root at every moment. A card
/// that shows none is read once more.
pub(crate) fn root_card_id(card: &dyn CardFs) -> Option<u64> {
    let read = |name: &str| card.read(&format!("/.mstream/{name}"), MAX_FILE).ok().flatten();
    let valid = |name| read(name).and_then(|b| Manifest::read(&b, msmf::Uses::ALL).ok());
    let look = || {
        let (bin, tmp) = (valid("manifest.bin"), valid("manifest.tmp"));
        let candidate = |m: &Option<Manifest>| m.as_ref().map(Manifest::candidate);
        let manifest = match msmf::elect(candidate(&bin), candidate(&tmp)).pick {
            Pick::Bin => bin,
            Pick::Tmp => tmp,
            Pick::None => None,
        };
        manifest.map(|m| m.header.card_id)
    };
    look().or_else(look)
}

/// 2.5.4: both roots validated, the election, then the companions the
/// winner names, each valid only when it validates and matches its entry.
/// `read` gives a file whole, `head` a waveform index's [`head_of`].
pub(crate) fn settle_root(
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
    head: &dyn Fn(&str) -> Option<Head>,
) -> Option<Root> {
    let valid = |name| read(name).and_then(|b| Manifest::read(&b, msmf::Uses::ALL).ok());
    let (bin, tmp) = (valid("manifest.bin"), valid("manifest.tmp"));
    let Election { pick, same_commit } = msmf::elect(
        bin.as_ref().map(Manifest::candidate),
        tmp.as_ref().map(Manifest::candidate),
    );
    let (file, manifest) = match pick {
        Pick::Bin => ("manifest.bin", bin?),
        Pick::Tmp => ("manifest.tmp", tmp?),
        Pick::None => return None,
    };
    let tags = match read(&manifest.tags.name()) {
        None => Err(Why::Missing),
        Some(bytes) => match mptg::read(&bytes, mptg::Uses::ALL) {
            Ok(tags) => match msmf::companion_matches(&manifest.tags, &tags.header, tags.source, None) {
                true => Ok(tags),
                false => Err(Why::Missing),
            },
            Err(why) => Err(why),
        },
    };
    let autodj = manifest.autodj.as_ref().map(|entry| {
        let bytes = read(&entry.name()).ok_or(Why::Missing)?;
        let table = mpdj::Table::open(&bytes)?;
        table.check(mpdj::Uses::ALL)?;
        let ok = msmf::companion_matches(entry, table.header(), 0, Some(&table.sig));
        if ok { Ok(()) } else { Err(Why::Missing) }
    });
    // Its frame and its row, as the device checks them: a bad slot costs only
    // that slot (WAVEFORM-INDEX.md 7.2, 7.3), so no slot is read here, and a
    // look at a card costs one small read of a file of any size.
    let waves = manifest.waves.as_ref().map(|entry| {
        let (start, size) = head(&entry.name()).ok_or(Why::Missing)?;
        let header = mpwf::open_head(&start, size)?;
        let ok = msmf::companion_matches(entry, &header, 0, None);
        if ok { Ok(()) } else { Err(Why::Missing) }
    });
    Some(Root { file, twice: same_commit, manifest, tags, autodj, waves })
}

/// 2.12.5: `pending.bin`, or a valid `pending.tmp` that wins by 2.5.4's rule.
fn settle_pending(read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<mspd::Plan> {
    let valid = |name| read(name).and_then(|b| mspd::Plan::read(&b).ok());
    let (bin, tmp) = (valid("pending.bin"), valid("pending.tmp"));
    let candidate = |plan: &Option<mspd::Plan>| plan.as_ref().map(mspd::Plan::candidate);
    match msmf::elect(candidate(&bin), candidate(&tmp)).pick {
        Pick::Bin => bin,
        Pick::Tmp => tmp,
        Pick::None => None,
    }
}

/// 2.12.7's read, for `X` = `state` or `resume`: the valid file, or of two
/// different valid ones the higher `seq` (equal: `X.json`); two byte-equal
/// files are one write seen twice. A file of a `version` other than `known`
/// stops the software, whichever of the two it is: it reads none of it, and
/// that file is the one named, with its version. Nothing is finished or
/// deleted here.
pub(crate) fn settle_private(json: Option<&[u8]>, new: Option<&[u8]>, x: &str, known: u64) -> Private {
    let format = format!("mstream-card-{x}");
    let valid = |bytes: Option<&[u8]>| bytes.and_then(|b| private_value(b, &format, known));
    let twice = matches!((json, new), (Some(a), Some(b)) if a == b);
    for (file, form) in [(format!("{x}.json"), valid(json)), (format!("{x}.new"), valid(new))] {
        if let Some((_, _, version)) = form.filter(|f| f.2 != known) {
            return Private { file: Some(file), version, twice, ..Private::default() };
        }
    }
    let pick = match (valid(json), valid(new)) {
        (Some(j), Some(n)) if n.1 > j.1 => Some((format!("{x}.new"), n)),
        (Some(j), _) => Some((format!("{x}.json"), j)),
        (None, Some(n)) => Some((format!("{x}.new"), n)),
        (None, None) => None,
    };
    match pick {
        Some((file, (value, seq, version))) => {
            Private { file: Some(file), value: Some(value), seq, version, twice }
        }
        None => Private { twice, ..Private::default() },
    }
}

/// A private file is valid when it is UTF-8 with no byte-order mark that
/// parses whole as one object with its own `format`, no member named twice
/// in any object, an integer `version` from 1 and an integer `seq` from 1 to
/// 2^53 − 1 (2.12.7): the object, its seq and its version. A version other
/// than `known` is a newer software's, whose members, `seq` among them,
/// this one doesn't read: seq 0 then.
fn private_value(bytes: &[u8], format: &str, known: u64) -> Option<(Value, u64, u64)> {
    let text = std::str::from_utf8(bytes).ok().filter(|t| !t.starts_with('\u{FEFF}'))?;
    let value = serde_json::from_str::<Unique>(text).ok()?.0;
    let object = value.as_object()?;
    if object.get("format")?.as_str()? != format {
        return None;
    }
    let version = object.get("version")?.as_u64().filter(|v| *v >= 1)?;
    if version != known {
        return Some((value, 0, version));
    }
    let seq = object.get("seq")?.as_u64().filter(|s| (1..1u64 << 53).contains(s))?;
    Some((value, seq, version))
}

/// The `seq` of a private file's next write (2.12.7): one more than `seq`,
/// or 1 again past 2^53 − 1, so a file at the last one (a copied file, or a
/// hostile one) is still replaced. The read then takes the file before
/// over the new one only while the write is cut before its delete: that
/// file stays, as it does at any such cut.
pub(crate) fn next_seq(seq: u64) -> u64 {
    if seq < (1 << 53) - 1 { seq + 1 } else { 1 }
}

/// JSON as serde_json reads it into a [`Value`], but for an object with a
/// member named twice, which is an error here: serde_json keeps the last
/// one, and 2.12.7 makes such a file invalid.
struct Unique(Value);

impl<'de> serde::Deserialize<'de> for Unique {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Unique, D::Error> {
        d.deserialize_any(UniqueVisitor)
    }
}

struct UniqueVisitor;

impl<'de> serde::de::Visitor<'de> for UniqueVisitor {
    type Value = Unique;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("JSON with each object's members named once")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Unique, E> {
        Ok(Unique(Value::Bool(v)))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }

    fn visit_str<E>(self, v: &str) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }

    fn visit_unit<E>(self) -> Result<Unique, E> {
        Ok(Unique(Value::Null))
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut items: A) -> Result<Unique, A::Error> {
        let mut out = Vec::new();
        while let Some(Unique(v)) = items.next_element()? {
            out.push(v);
        }
        Ok(Unique(Value::Array(out)))
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut members: A) -> Result<Unique, A::Error> {
        let mut out = serde_json::Map::new();
        while let Some(name) = members.next_key::<String>()? {
            if out.contains_key(&name) {
                return Err(serde::de::Error::custom("a member named twice"));
            }
            let Unique(v) = members.next_value()?;
            out.insert(name, v);
        }
        Ok(Unique(Value::Object(out)))
    }
}

/// Walks `/music` as the device's walk would list it, dot names left out
/// (2.2), counting what is there and what no ledger row lists. The folder is
/// found by name in any case: FAT matches names case-insensitively, and a
/// utf8 Linux mount doesn't.
fn summarize_music(card: &dyn CardFs, device: &DeviceTxt, listed: &HashSet<&str>) -> io::Result<Music> {
    let mut music = Music::default();
    let top = card.list("/")?.into_iter().find(|i| i.dir && i.name.eq_ignore_ascii_case("music"));
    let Some(top) = top else { return Ok(music) };
    music.present = true;
    // (card path, path relative to /music, depth)
    let mut stack = vec![(format!("/{}", top.name), String::new(), 0usize)];
    while let Some((dir, rel, depth)) = stack.pop() {
        let Ok(items) = card.list(&dir) else { continue };
        for item in items.into_iter().filter(|i| !i.name.starts_with('.')) {
            let rel = if rel.is_empty() { item.name.clone() } else { format!("{rel}/{}", item.name) };
            if item.dir {
                music.folders += 1;
                if depth + 1 < WALK_DEPTH {
                    stack.push((format!("{dir}/{}", item.name), rel, depth + 1));
                }
                continue;
            }
            music.files += 1;
            let audio = item.name.rsplit_once('.').is_some_and(|(_, ext)| device.lists(ext));
            if audio {
                music.audio += 1;
                music.audio_bytes += item.size;
                if !listed.contains(rel.as_str()) {
                    music.unlisted += 1;
                    music.unlisted_bytes += item.size;
                }
            }
        }
    }
    Ok(music)
}

/// `device card-probe`, undocumented: every volume [`find`] looked at, as
/// JSON on stdout — its facts, its disk, its verdict with every reason, and
/// for an accepted card what [`inspect`] reads on it. For the real-card
/// checks; the listener's `device cards` waits for its UX contract. Read
/// only. Exit 0, or 2 when the OS can't list its volumes.
pub(crate) fn probe(out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let found = match find() {
        Ok(found) => found,
        Err(e) => {
            let _ = writeln!(err, "mstream-player: the volumes can't be listed: {e}");
            return 2;
        }
    };
    let cards: Vec<Value> = found
        .iter()
        .map(|f| {
            let mut card = found_json(f);
            if let Some(mounted) = Mounted::of(f) {
                card["inspect"] = match inspect(&mounted) {
                    Ok(seen) => inspection_json(&seen),
                    Err(e) => json!({ "error": e.to_string() }),
                };
            }
            card
        })
        .collect();
    let _ = writeln!(out, "{}", serde_json::to_string_pretty(&Value::Array(cards)).unwrap_or_default());
    0
}

fn found_json(f: &Found) -> Value {
    let (v, d) = (&f.volume, &f.disk);
    let refusals: Vec<Value> = f
        .refusals
        .iter()
        .map(|r| match r {
            Refusal::System(why) | Refusal::Shared(why) => json!({ "code": r.code(), "what": why }),
            Refusal::Filesystem(fs) => json!({ "code": r.code(), "what": fs.name() }),
            Refusal::Table(table) => json!({ "code": r.code(), "what": table.name() }),
            _ => json!({ "code": r.code() }),
        })
        .collect();
    let clock = match v.clock {
        Clock::Bias => json!("bias"),
        Clock::Offset(seconds) => json!({ "offset": seconds }),
        Clock::Local => json!("local"),
    };
    json!({
        "path": v.path.display().to_string(),
        "device": v.device,
        "fs": v.fs.name(),
        "table": v.table.name(),
        "label": v.label,
        "serial": v.serial.as_ref().map(Serial::to_string),
        "size": v.space.map(|s| s.size),
        "free": v.space.map(|s| s.free),
        "cluster": v.space.map(|s| s.cluster),
        "readOnly": v.read_only,
        "utf8": v.utf8,
        "clock": clock,
        "disk": {
            "id": d.id,
            "removable": d.removable,
            "bus": d.bus.name(),
            "readOnly": d.read_only,
            "system": d.system,
            "others": d.others,
        },
        "accepted": f.accepted(),
        "refusals": refusals,
    })
}

fn inspection_json(seen: &Inspection) -> Value {
    let root = seen.root.as_ref().map(|r| {
        let m = &r.manifest;
        let tags = match &r.tags {
            Ok(t) => json!({
                "name": m.tags.name(),
                "records": t.records.len(),
                "ledger": t.has_ledger,
                "rows": t.records.iter().filter(|e| e.ledger.is_some()).count(),
            }),
            Err(why) => json!({ "name": m.tags.name(), "absent": why.name() }),
        };
        let verdict = |v: &Result<(), Why>| match v {
            Ok(()) => json!("valid"),
            Err(why) => json!({ "absent": why.name() }),
        };
        json!({
            "file": r.file,
            "twice": r.twice,
            "generation": m.header.generation,
            "cardId": format!("0x{:016X}", m.header.card_id),
            "commitId": format!("0x{:016X}", m.commit_id),
            "final": m.is_final(),
            "producer": m.producer,
            "roots": m.roots,
            "servers": m.servers.len() + 1,
            "tags": tags,
            "autodj": r.autodj.as_ref().map(verdict),
            "waves": r.waves.as_ref().map(verdict),
        })
    });
    let private = |p: &Private| {
        let pick = |key: &str| p.value.as_ref().and_then(|v| v.get(key)).cloned();
        json!({
            "file": p.file,
            "seq": p.seq,
            "version": p.version,
            "twice": p.twice,
            "label": pick("label"),
            "cardId": pick("cardId"),
        })
    };
    let d = &seen.device;
    let m = &seen.music;
    json!({
        "root": root,
        "newer": seen.newer,
        "pending": seen.pending.as_ref().map(|p| json!({ "ops": p.ops.len(), "base": p.base_generation })),
        "state": private(&seen.state),
        "resume": private(&seen.resume),
        "deviceTxt": {
            "present": d.present,
            "firmware": d.firmware,
            "codecs": d.codecs,
            "extensions": d.extensions,
            "mpdj": d.writes_mpdj(),
            "mpwf": d.writes_mpwf(),
        },
        "music": {
            "present": m.present,
            "folders": m.folders,
            "files": m.files,
            "audio": m.audio,
            "audioBytes": m.audio_bytes,
            "unlisted": m.unlisted,
            "unlistedBytes": m.unlisted_bytes,
        },
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("test/fixtures/card/golden");
        std::fs::read(dir.join(name)).unwrap()
    }

    /// A card in memory: files by card path with their stamps, folders
    /// implied.
    #[derive(Default)]
    struct Card {
        files: BTreeMap<String, (Vec<u8>, u32)>,
    }

    impl Card {
        fn put(&mut self, path: &str, bytes: &[u8]) -> &mut Self {
            self.files.insert(path.to_string(), (bytes.to_vec(), 0x5D47_73D5));
            self
        }

        fn golden(&mut self, name: &str, as_name: &str) -> &mut Self {
            self.put(&format!("/.mstream/{as_name}"), &fixture(name))
        }
    }

    impl CardFs for Card {
        fn list(&self, dir: &str) -> io::Result<Vec<Item>> {
            let prefix = if dir == "/" { "/".to_string() } else { format!("{dir}/") };
            let mut items: BTreeMap<String, Item> = BTreeMap::new();
            for (path, (bytes, fat_time)) in &self.files {
                let Some(rest) = path.strip_prefix(&prefix) else { continue };
                let (name, dir) = match rest.split_once('/') {
                    Some((name, _)) => (name, true),
                    None => (rest, false),
                };
                let size = if dir { 0 } else { bytes.len() as u64 };
                let item = Item { name: name.to_string(), dir, size, fat_time: *fat_time };
                items.insert(name.to_string(), item);
            }
            if items.is_empty() && dir != "/" {
                return Err(io::ErrorKind::NotFound.into());
            }
            Ok(items.into_values().collect())
        }

        fn stat(&self, path: &str) -> io::Result<Option<Item>> {
            let (dir, name) = path.rsplit_once('/').unwrap();
            let items = self.list(if dir.is_empty() { "/" } else { dir }).unwrap_or_default();
            Ok(items.into_iter().find(|i| i.name == name))
        }

        fn read(&self, path: &str, max: usize) -> io::Result<Option<Vec<u8>>> {
            Ok(self.files.get(path).map(|f| f.0.clone()).filter(|b| b.len() <= max))
        }

        fn read_at(&self, path: &str, offset: u64, len: usize) -> io::Result<Vec<u8>> {
            let bytes = &self.files.get(path).ok_or(io::ErrorKind::NotFound)?.0;
            let start = (offset as usize).min(bytes.len());
            Ok(bytes[start..(start + len).min(bytes.len())].to_vec())
        }
    }

    /// A card read while a run commits to it: `manifest.bin` is read just
    /// after the commit deleted it, and `manifest.tmp` just after the commit
    /// renamed it into place. Every read after those two is the card's.
    struct Committing {
        card: Card,
        reads: std::cell::RefCell<Vec<String>>,
    }

    impl CardFs for Committing {
        fn list(&self, dir: &str) -> io::Result<Vec<Item>> {
            self.card.list(dir)
        }

        fn stat(&self, path: &str) -> io::Result<Option<Item>> {
            self.card.stat(path)
        }

        fn read(&self, path: &str, max: usize) -> io::Result<Option<Vec<u8>>> {
            let mut reads = self.reads.borrow_mut();
            reads.push(path.to_string());
            if reads.len() <= 2 { Ok(None) } else { self.card.read(path, max) }
        }

        fn read_at(&self, path: &str, offset: u64, len: usize) -> io::Result<Vec<u8>> {
            self.card.read_at(path, offset, len)
        }
    }

    #[test]
    fn a_root_read_across_a_commits_rename_is_read_once_more() {
        let mut card = Card::default();
        card.golden("manifest.bin", "manifest.bin");
        let id = root_card_id(&card).expect("the card's root");
        // The card has a root at every moment, and the two reads fall on
        // either side of the rename: neither file is where it is looked for.
        let committing = Committing { card, reads: Default::default() };
        assert_eq!(root_card_id(&committing), Some(id), "read again, it is the card it was");
        let (bin, tmp) = ("/.mstream/manifest.bin", "/.mstream/manifest.tmp");
        assert_eq!(*committing.reads.borrow(), [bin, tmp, bin, tmp]);
        // A card with no root has none at the second look either.
        let empty = Committing { card: Card::default(), reads: Default::default() };
        assert_eq!(root_card_id(&empty), None);
        assert_eq!(*empty.reads.borrow(), [bin, tmp, bin, tmp]);
    }

    fn card_disk() -> Disk {
        let (system, others) = (Vec::new(), Vec::new());
        Disk { id: "sdz".into(), removable: true, bus: Bus::Usb, read_only: false, system, others }
    }

    fn card_volume(path: &Path) -> Volume {
        Volume {
            path: path.to_path_buf(),
            device: "sdz1".into(),
            fs: Fs::Fat32,
            table: Table::Mbr,
            label: "CARD".into(),
            serial: Some(Serial::Fat(0x1234_ABCD)),
            space: None,
            read_only: false,
            utf8: Some(true),
            clock: Clock::Offset(0),
        }
    }

    fn codes(disk: &Disk, volume: &Volume) -> Vec<&'static str> {
        judge(disk, volume).iter().map(Refusal::code).collect()
    }

    #[test]
    fn the_rule_takes_a_card_and_names_every_reason_it_refuses_one() {
        let (disk, volume) = (card_disk(), card_volume(Path::new("/media/card")));
        assert!(judge(&disk, &volume).is_empty());
        // A slot that says removable=0 passes by its bus; an MMC host's
        // soldered eMMC doesn't, nor any other fixed disk.
        assert!(judge(&Disk { removable: false, bus: Bus::Sd, ..card_disk() }, &volume).is_empty());
        assert!(judge(&Disk { removable: false, bus: Bus::Mmc, ..card_disk() }, &volume).is_empty());
        assert_eq!(codes(&Disk { removable: false, bus: Bus::Emmc, ..card_disk() }, &volume), ["fixed-disk"]);
        assert_eq!(codes(&Disk { removable: false, bus: Bus::Nvme, ..card_disk() }, &volume), ["fixed-disk"]);
        // Removable media on any bus is a card's shape.
        assert!(judge(&Disk { bus: Bus::Unknown, ..card_disk() }, &volume).is_empty());

        let system = Disk { system: vec!["/".into()], ..card_disk() };
        assert_eq!(judge(&system, &volume), [Refusal::System(vec!["/".into()])]);
        let shared = Disk { others: vec!["ext4 on sdz2".into()], ..card_disk() };
        assert_eq!(codes(&shared, &volume), ["shared-disk"]);
        let filesystems =
            [(Fs::ExFat, "exfat"), (Fs::Ntfs, "ntfs"), (Fs::Fat12, "fat12"), (Fs::Other("ext4".into()), "filesystem")];
        for (fs, code) in filesystems {
            assert_eq!(codes(&disk, &Volume { fs, ..volume.clone() }), [code]);
        }
        assert!(judge(&disk, &Volume { fs: Fs::Fat16, ..volume.clone() }).is_empty());
        assert_eq!(codes(&disk, &Volume { table: Table::Gpt, ..volume.clone() }), ["gpt"]);
        let apm = Volume { table: Table::Other("apm".into()), ..volume.clone() };
        assert_eq!(codes(&disk, &apm), ["partition-table"]);
        // No table, or one the OS wouldn't name: a sync may write.
        assert!(judge(&disk, &Volume { table: Table::None, ..volume.clone() }).is_empty());
        assert!(judge(&disk, &Volume { table: Table::Unknown, ..volume.clone() }).is_empty());
        assert_eq!(codes(&disk, &Volume { read_only: true, ..volume.clone() }), ["read-only"]);
        assert_eq!(codes(&Disk { read_only: true, ..card_disk() }, &volume), ["read-only"]);
        assert_eq!(codes(&disk, &Volume { utf8: Some(false), ..volume.clone() }), ["not-utf8"]);
        assert!(judge(&disk, &Volume { utf8: None, ..volume.clone() }).is_empty());

        // All of them at once, in the rule's order.
        let system = vec!["swap".into()];
        let worst = Disk { removable: false, bus: Bus::Nvme, read_only: true, system, ..shared };
        let all = Volume { fs: Fs::ExFat, table: Table::Gpt, utf8: Some(false), ..volume };
        assert_eq!(
            codes(&worst, &all),
            ["system-disk", "fixed-disk", "shared-disk", "exfat", "gpt", "read-only", "not-utf8"]
        );
    }

    #[test]
    fn fat_widths_serials_and_clocks() {
        // FatFs's boundaries, each one past the spec's: the player's reading
        // is the one that counts.
        assert_eq!(Fs::fat_of_clusters(4085), Fs::Fat12);
        assert_eq!(Fs::fat_of_clusters(4086), Fs::Fat16);
        assert_eq!(Fs::fat_of_clusters(65_524), Fs::Fat16);
        let volume = card_volume(Path::new("/c"));
        let width = |clusters| Volume { fs: Fs::fat_of_clusters(clusters), ..volume.clone() };
        assert_eq!(codes(&card_disk(), &width(65_525)), ["filesystem"], "no width the player reads");
        assert_eq!(Fs::fat_of_clusters(65_526), Fs::Fat32);
        assert_eq!(Serial::parse("1A2B-3C4D"), Serial::Fat(0x1A2B_3C4D));
        assert_eq!(Serial::Fat(0x0001_00AB).to_string(), "0001-00AB");
        assert_eq!(Serial::parse("0f1e2d3c-aaaa"), Serial::Uuid("0f1e2d3c-aaaa".into()));
        assert_eq!(Serial::parse("1A2B-3C4G"), Serial::Uuid("1A2B-3C4G".into()));

        // 2.3.4's example: 2026-10-07 14:30:42 is 0x5D4773D5 on the card's
        // wall clock. A mount at UTC reports it as that instant; one an hour
        // east as an hour before.
        let at = 1_791_383_442;
        assert_eq!(fat_of(Clock::Offset(0), at), 0x5D47_73D5);
        assert_eq!(fat_of(Clock::Offset(3600), at - 3600), 0x5D47_73D5);
        assert_eq!(fat_of(Clock::Offset(0), at + 3600), 0x5D47_7BD5);
        assert_eq!(fat_of(Clock::Offset(0), FAT_EPOCH - 2), 0, "before 1980: no stamp");
        // Windows' bias and a Mac's offset are this machine's own: whole
        // quarter hours, within a day.
        for clock in [Clock::Bias, Clock::Local] {
            let wall = match clock {
                Clock::Bias => windows::local_wall(at),
                _ => at + macos::local_offset(),
            };
            assert_eq!((wall - at) % 900, 0, "{clock:?}");
            assert!((wall - at).abs() <= 86_400, "{clock:?}");
        }
        // A listed name as stored: NFC again on a Mac, as listed elsewhere.
        let nfd = std::ffi::OsStr::new("Cafe\u{301}");
        assert_eq!(stored_name(nfd), if cfg!(target_os = "macos") { "Caf\u{E9}" } else { "Cafe\u{301}" });
        assert_eq!(stored_name(std::ffi::OsStr::new("Caf\u{E9}")), "Caf\u{E9}");
    }

    fn music(card: &mut Card) {
        card.put("/music/Artist/Album/01 - Title.mp3", &[1; 1000]);
        card.put("/music/Artist/x.mp3", &[2; 1185]);
        card.put("/music/Mine/song.MP3", &[3; 500]);
        card.put("/music/Mine/notes.txt", b"not audio");
        card.put("/music/.hidden/x.mp3", &[4; 10]);
        card.put("/.player/device.txt", &fixture("device.txt"));
    }

    #[test]
    fn a_card_with_no_transfer_data_has_all_its_music_unlisted() {
        let mut card = Card::default();
        card.put("/Music/Artist/a.mp3", &[0; 100]);
        card.put("/Music/Artist/b.flac", &[0; 50]);
        card.put("/Music/Artist/c.opus", &[0; 25]);
        let seen = inspect(&card).unwrap();
        assert!(seen.root.is_none() && seen.pending.is_none() && seen.newer.is_empty());
        assert!(!seen.device.present, "no device.txt: the no-file values");
        assert_eq!(seen.state, Private::default());
        // The no-file extensions are mp3 and flac: Opus isn't the walk's
        // audio until the player says it reads it.
        let m = seen.music;
        assert_eq!((m.present, m.folders, m.files, m.audio, m.audio_bytes), (true, 1, 3, 2, 150));
        assert_eq!((m.unlisted, m.unlisted_bytes), (2, 150));
    }

    #[test]
    fn a_filled_card_reads_as_its_root_names_it() {
        let mut card = Card::default();
        card.golden("manifest.bin", "manifest.bin");
        card.golden("tags-0000002a.bin", "tags-0000002a.bin");
        card.golden("autodj-00000029.bin", "autodj-00000029.bin");
        music(&mut card);
        let seen = inspect(&card).unwrap();
        let root = seen.root.as_ref().unwrap();
        assert_eq!((root.file, root.twice), ("manifest.bin", false));
        assert_eq!(root.manifest.header.generation, 42);
        assert_eq!(root.manifest.header.card_id, 0x5EED_C0DE_0A1B_2C3D);
        assert_eq!(root.manifest.roots, ["Lib A", "Lib B"]);
        let tags = root.tags.as_ref().unwrap();
        assert_eq!(tags.records.len(), 15);
        assert!(tags.has_ledger);
        assert_eq!(root.autodj, Some(Ok(())));
        assert!(seen.device.present && seen.device.writes_mpdj());
        // Two of the three audio files are the ledger's; the listener's song
        // is the third (an extension in any case), and the dot folder isn't
        // walked.
        let m = seen.music;
        assert_eq!((m.files, m.audio, m.unlisted, m.unlisted_bytes), (4, 3, 1, 500));

        // A tags file that isn't the one the root names is absent; the root
        // stays.
        card.golden("tags-00000007.bin", "tags-0000002a.bin");
        let seen = inspect(&card).unwrap();
        assert_eq!(seen.root.as_ref().unwrap().tags.as_ref().err(), Some(&Why::Missing));
        assert_eq!(seen.music.unlisted, 3, "with no ledger, all the audio is the listener's");

        // So is a missing Auto DJ index.
        card.files.remove("/.mstream/autodj-00000029.bin");
        assert_eq!(inspect(&card).unwrap().root.unwrap().autodj, Some(Err(Why::Missing)));
    }

    /// WAVEFORM-INDEX.md 7.2: the file counts as its root's row says, opened
    /// and matching. Anything else is absent, and the root stays. A bad slot
    /// isn't the file's: only that slot is lost (7.3).
    #[test]
    fn a_waveform_index_counts_when_its_root_names_it() {
        let hardening = |name: &str| {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("test/fixtures/card/hardening");
            std::fs::read(dir.join(name)).unwrap()
        };
        let mut card = Card::default();
        card.golden("manifest-waves.bin", "manifest.bin");
        card.golden("tags-0000002a.bin", "tags-0000002a.bin");
        card.golden("autodj-00000029.bin", "autodj-00000029.bin");
        card.golden("waves-0000002a.bin", "waves-0000002a.bin");
        let verdict = |card: &Card| {
            let root = inspect(card).unwrap().root.unwrap();
            assert_eq!((root.manifest.header.generation, root.tags.is_ok(), root.autodj), (43, true, Some(Ok(()))));
            root.waves
        };
        assert_eq!(verdict(&card), Some(Ok(())));
        let seen = inspection_json(&inspect(&card).unwrap());
        assert_eq!(seen["root"]["waves"], "valid");

        // Damage to a slot: the frame is good. A tool that verifies the whole
        // file says otherwise; a writer checks each slot it reuses.
        let mut damaged = fixture("waves-0000002a.bin");
        damaged[256 + 100] ^= 1;
        card.put("/.mstream/waves-0000002a.bin", &damaged);
        assert_eq!(verdict(&card), Some(Ok(())));
        assert_eq!(mpwf::Table::open(&damaged).unwrap().check(), Err(Why::WvSlotCrc));
        // The same with its CRCs made right: another headerCrc than the row's.
        card.put("/.mstream/waves-0000002a.bin", &hardening("mpwf-uses-device-slot-crc.bin"));
        assert_eq!(verdict(&card), Some(Err(Why::Missing)));

        // A file that doesn't open, gives its reason.
        card.put("/.mstream/waves-0000002a.bin", &hardening("mpwf-major-2.bin"));
        assert_eq!(verdict(&card), Some(Err(Why::Major)));
        let seen = inspect(&card).unwrap();
        assert_eq!(seen.newer, ["waves-0000002a.bin"], "a major this software doesn't know stops the writer");
        assert_eq!(inspection_json(&seen)["root"]["waves"]["absent"], "major");
        card.put("/.mstream/waves-0000002a.bin", &hardening("mpwf-rows-zero.bin"));
        assert_eq!(verdict(&card), Some(Err(Why::Enum)));

        // A file that opens and isn't the one the row names.
        card.golden("waves-one.bin", "waves-0000002a.bin");
        assert_eq!(verdict(&card), Some(Err(Why::Missing)));
        card.files.remove("/.mstream/waves-0000002a.bin");
        assert_eq!(verdict(&card), Some(Err(Why::Missing)));

        // A root that names none has no verdict, whatever the card holds.
        card.golden("waves-0000002a.bin", "waves-0000002a.bin");
        card.golden("manifest.bin", "manifest.bin");
        let root = inspect(&card).unwrap().root.unwrap();
        assert_eq!((root.manifest.waves, root.waves), (None, None));
        assert!(contract_named("waves-0000002a.bin") && contract_named("waves-old.bin"));
        assert!(!contract_named("waves-0000002a.tmp") && !contract_named("my-waves-0000002a.bin"));

        // No read.mpwf, or a device.txt that lists another major: no MPWF.
        assert!(!inspect(&card).unwrap().device.writes_mpwf());
        card.put("/.player/device.txt", &fixture("device.txt"));
        assert!(inspect(&card).unwrap().device.writes_mpwf());
        card.put("/.player/device.txt", b"contract=1\nread.mpwf=2\n");
        assert!(!inspect(&card).unwrap().device.writes_mpwf());
    }

    #[test]
    fn the_newer_root_wins_and_one_commit_seen_twice_is_said() {
        let mut card = Card::default();
        card.golden("manifest-min.bin", "manifest.bin");
        card.golden("tags-00000001.bin", "tags-00000001.bin");
        card.golden("manifest.bin", "manifest.tmp");
        let root = inspect(&card).unwrap().root.unwrap();
        assert_eq!((root.file, root.manifest.header.generation, root.twice), ("manifest.tmp", 42, false));
        assert_eq!(root.tags.err(), Some(Why::Missing), "tags-0000002a.bin isn't on this card");

        card.golden("manifest-min.bin", "manifest.tmp");
        let root = inspect(&card).unwrap().root.unwrap();
        assert_eq!((root.file, root.twice), ("manifest.bin", true));
        assert_eq!(root.tags.unwrap().records.len(), 0, "the empty first commit");

        // A broken root is absent.
        let mut bytes = card.files["/.mstream/manifest.tmp"].0.clone();
        bytes[60] ^= 1;
        card.put("/.mstream/manifest.tmp", &bytes);
        let root = inspect(&card).unwrap().root.unwrap();
        assert_eq!((root.file, root.twice), ("manifest.bin", false));
    }

    #[test]
    fn a_newer_major_or_private_version_stops_the_writer_and_a_plan_is_seen() {
        let mut card = Card::default();
        card.golden("manifest-min.bin", "manifest.bin");
        card.golden("tags-00000001.bin", "tags-00000001.bin");
        card.golden("pending.bin", "pending.bin");
        let mut newer = fixture("tags-00000007.bin");
        newer[4] = 2;
        card.put("/.mstream/tags-00000099.bin", &newer);
        card.put("/.mstream/notes-tags.bin", &newer);
        let seen = inspect(&card).unwrap();
        assert_eq!(seen.newer, ["tags-00000099.bin"], "a private name isn't 2.4.5's to read");
        assert!(seen.pending.is_some(), "a cut run's plan");
        assert!(seen.root.is_some(), "the root still reads: only the writer stops");

        card.put("/.mstream/state.json", br#"{"format":"mstream-card-state","version":2,"seq":3}"#);
        assert_eq!(inspect(&card).unwrap().newer, ["tags-00000099.bin", "state.json"]);
    }

    #[test]
    fn private_files_settle_by_their_read_rule() {
        let state = |seq: u64, label: &str| {
            let card_id = "0x5EEDC0DE0A1B2C3D";
            let text = format!(
                r#"{{"format":"mstream-card-state","version":1,"seq":{seq},"label":"{label}","cardId":"{card_id}"}}"#
            );
            text.into_bytes()
        };
        let pick = |json: Option<&[u8]>, new: Option<&[u8]>| {
            let p = settle_private(json, new, "state", STATE_VERSION);
            let label = p.value.as_ref().and_then(|v| v["label"].as_str().map(String::from));
            (p.file, p.seq, label, p.twice)
        };
        let (a, b) = (state(4, "Car"), state(5, "Car, renamed"));
        let (json, new) = (Some("state.json".to_string()), Some("state.new".to_string()));
        let (car, renamed) = (Some("Car".to_string()), Some("Car, renamed".to_string()));
        assert_eq!(pick(Some(&a), None), (json.clone(), 4, car.clone(), false));
        assert_eq!(pick(None, Some(&b)), (new.clone(), 5, renamed.clone(), false));
        assert_eq!(pick(Some(&a), Some(&b)), (new, 5, renamed.clone(), false));
        assert_eq!(pick(Some(&b), Some(&a)), (json.clone(), 5, renamed, false));
        assert_eq!(pick(Some(&a), Some(&a)), (json.clone(), 4, car.clone(), true));
        let torn = &b[..b.len() - 3];
        assert_eq!(pick(Some(&a), Some(torn)), (json, 4, car, false));
        // Invalid: a byte-order mark, another format, a seq of 0, a version
        // below 1, no object.
        let bom = [b"\xEF\xBB\xBF".as_slice(), &a].concat();
        let resume = br#"{"format":"mstream-card-resume","version":1,"seq":1}"#;
        let zero = br#"{"format":"mstream-card-state","version":1,"seq":0}"#;
        let v0 = br#"{"format":"mstream-card-state","version":0,"seq":1}"#;
        for bad in [bom.as_slice(), resume, zero, v0, b"[1]", b"{"] {
            assert_eq!(pick(Some(bad), None), (None, 0, None, false), "{}", String::from_utf8_lossy(bad));
        }
        // A member named twice, at any depth, is invalid too: serde_json
        // alone would keep the last.
        let nested = br#"{"format":"mstream-card-state","version":1,"seq":2,"x":{"a":1,"a":2}}"#;
        assert_eq!(pick(Some(nested), None), (None, 0, None, false));
        // A newer version stops the software from either file, even the one
        // a lower seq would leave aside.
        let v2 = br#"{"format":"mstream-card-state","version":2,"seq":1}"#;
        let p = settle_private(Some(&b), Some(v2), "state", STATE_VERSION);
        assert_eq!((p.file.as_deref(), p.version, p.value), (Some("state.new"), 2, None));
    }

    /// vectors.json's privateFiles.settle (2.12.7), as a look that only reads
    /// takes it: which file counts, its seq, one write seen twice, a version
    /// that stops the software. The deletes, the rename and the next seq are
    /// a run's (the engine's, not built yet).
    #[test]
    fn private_files_settle_as_the_vectors_say() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("test/fixtures/card/vectors.json");
        let v: Value = serde_json::from_slice(&std::fs::read(path).expect("vectors.json")).expect("JSON");
        let cases = v["privateFiles"]["settle"].as_array().expect("settle");
        assert_eq!(cases.len(), 20);
        for c in cases {
            let (stem, note) = (c["stem"].as_str().expect("a stem"), c["note"].as_str().expect("a note"));
            let file = |key: &str| c[key].as_str().map(str::as_bytes);
            let p = settle_private(file("json"), file("new"), stem, STATE_VERSION);
            if c["stops"].as_bool().expect("stops") {
                assert!(p.file.is_some() && p.version != STATE_VERSION && p.value.is_none(), "{note}");
                continue;
            }
            assert_eq!(p.file.as_deref().unwrap_or("none"), c["pick"].as_str().expect("a pick"), "{note}");
            assert_eq!(p.seq, c["seq"].as_u64().unwrap_or(0), "{note}");
            assert_eq!(p.twice, c["diskCheck"].as_bool().expect("diskCheck"), "{note}");
        }
    }

    #[test]
    fn a_read_with_no_cap_reads_the_whole_file() {
        let root = std::env::temp_dir().join(format!("mstream-card-read-{}", std::process::id()));
        std::fs::create_dir_all(root.join(".mstream")).unwrap();
        std::fs::write(root.join(".mstream/manifest.bin"), b"a whole root").unwrap();
        let card = Mounted { root: root.clone(), clock: Clock::Offset(0), folder: false };
        let whole = card.read("/.mstream/manifest.bin", usize::MAX);
        let capped = card.read("/.mstream/manifest.bin", 4);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(whole.unwrap().as_deref(), Some(b"a whole root".as_slice()));
        assert_eq!(capped.unwrap(), None, "past its cap: none");
    }

    #[test]
    fn a_card_path_is_names_under_the_volume_and_nothing_else() {
        let root = std::env::temp_dir().join("mstream-card-root");
        let card = Mounted { root: root.clone(), clock: Clock::Offset(0), folder: false };
        let path = card.host("/music/A B/01 - Title.mp3").unwrap();
        assert_eq!(path, root.join("music").join("A B").join("01 - Title.mp3"));
        assert_eq!(card.host("/").unwrap(), root);
        assert_eq!(card.host("/music/...x").unwrap(), root.join("music").join("...x"));
        // A name a card can't hold: Windows would push a drive, a share or a
        // device in place of the root, or climb out by a backslash.
        let escapes = [
            "/music/../escape",
            "/./music",
            "/C:/Windows/x",
            "/C:",
            r"/\\host/share/x",
            r"/\\?\C:\x",
            r"/\\.\PhysicalDrive0",
            r"/music/a\..\..\b",
            "/music/a.mp3:stream",
            "/music/a\0b",
        ];
        for path in escapes {
            assert!(card.host(path).is_err(), "{path:?}");
        }
        // What Windows opens as another name or as a device; elsewhere a
        // name like any other.
        let devices = ["CON", "aux.mp3", "Com1.flac", "lpt¹", "nul .txt"];
        for name in devices.into_iter().chain(["x.", "x ", "dir./x.mp3"]) {
            let path = format!("/music/{name}");
            assert_eq!(card.host(&path).is_err(), cfg!(windows), "{path:?}");
        }
        for path in ["/music/CONCERT.mp3", "/music/COM10.mp3", "/music/Auxiliary/x.mp3", "/music/.x"] {
            assert!(card.host(path).is_ok(), "{path:?}");
        }
    }

    #[test]
    fn a_mounted_card_lists_reads_and_reads_back_its_stamps() {
        let dir = std::env::temp_dir().join(format!("mstream-card-volume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("music/Artist")).unwrap();
        let file = dir.join("music/Artist/01 - Title.mp3");
        std::fs::write(&file, (0..=255u8).cycle().take(10_000).collect::<Vec<_>>()).unwrap();
        let at = UNIX_EPOCH + std::time::Duration::from_secs(1_791_383_442);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();

        let refused = Found::new(Volume { read_only: true, ..card_volume(&dir) }, card_disk());
        assert!(Mounted::of(&refused).is_none(), "a refused volume is never opened");
        let found = Found::new(card_volume(&dir), card_disk());
        let card = Mounted::of(&found).unwrap();

        let names: Vec<String> = card.list("/").unwrap().into_iter().map(|i| i.name).collect();
        assert_eq!(names, ["music"]);
        let item = card.stat("/music/Artist/01 - Title.mp3").unwrap().unwrap();
        assert_eq!((item.name.as_str(), item.dir, item.size), ("01 - Title.mp3", false, 10_000));
        assert_eq!(item.fat_time, 0x5D47_73D5, "a UTC clock gives the stamp back unchanged");
        assert_eq!(card.list("/music/Artist").unwrap(), [item]);
        assert!(card.stat("/music/none.mp3").unwrap().is_none());
        assert!(card.read("/music/none.mp3", 10).unwrap().is_none());
        assert!(card.read("/music/Artist/01 - Title.mp3", 9_999).unwrap().is_none(), "past max: absent");
        assert_eq!(card.read("/music/Artist/01 - Title.mp3", 10_000).unwrap().unwrap().len(), 10_000);
        assert_eq!(card.read_at("/music/Artist/01 - Title.mp3", 9_998, 4096).unwrap(), [14, 15]);
        assert!(card.read("/music/../escape", 10).is_err(), "no card path leaves the volume");
        let seen = inspect(&card).unwrap();
        assert!(seen.root.is_none());
        assert_eq!((seen.music.audio, seen.music.unlisted), (1, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mounted_card_writes_as_a_run_needs() {
        let dir = std::env::temp_dir().join(format!("mstream-card-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let found = Found::new(card_volume(&dir), card_disk());
        let card = Mounted::of(&found).unwrap();
        assert_eq!(card.key(), dir.display().to_string());
        card.mkdir("/.mstream").unwrap();
        let mut f = card.create("/.mstream/a.tmp").unwrap();
        f.write_all(b"bytes and more").unwrap();
        f.set_len(5).unwrap();
        f.sync().unwrap();
        drop(f);
        let mut g = card.create("/.mstream/b.bin").unwrap();
        g.write_all(b"other").unwrap();
        drop(g);
        // A rename never replaces a file: a run deletes it first (2.12.1).
        let taken = card.rename("/.mstream/a.tmp", "/.mstream/b.bin").unwrap_err();
        assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
        card.delete("/.mstream/b.bin").unwrap();
        card.rename("/.mstream/a.tmp", "/.mstream/b.bin").unwrap();
        assert_eq!(card.read("/.mstream/b.bin", 99).unwrap(), Some(b"bytes".to_vec()));
        // One that changes a name's case alone keeps the file in its place.
        card.rename("/.mstream/b.bin", "/.mstream/B.bin").unwrap();
        assert_eq!(card.list("/.mstream").unwrap()[0].name, "B.bin");
        let mut h = card.open("/.mstream/B.bin").unwrap();
        let mut back = String::new();
        h.read_to_string(&mut back).unwrap();
        assert_eq!(back, "bytes");
        drop(h);
        card.mkdir("/.mstream/stage").unwrap();
        card.rmdir("/.mstream/stage").unwrap();
        // run.lock: a second handle can't take its lock while the first
        // holds it (Windows keeps it from reading the file meanwhile too).
        let mut lock = card.lock_file("/.mstream/run.lock").unwrap();
        assert!(lock.try_lock().unwrap());
        lock.replace(b"{}").unwrap();
        let mut other = card.lock_file("/.mstream/run.lock").unwrap();
        assert!(!other.try_lock().unwrap(), "held");
        assert!(lock.alive());
        drop(lock);
        assert!(other.try_lock().unwrap(), "let go");
        assert_eq!(other.read_all().unwrap(), b"{}");
        drop(other);
        // Nothing leaves the volume.
        assert!(card.create("/../escape").is_err());
        assert!(card.rename("/.mstream/B.bin", "/../B.bin").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_read_alone_is_opened_to_read_alone() {
        let dir = std::env::temp_dir().join(format!("mstream-card-alone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("music/Artist")).unwrap();
        let song = dir.join("music/Artist/01.mp3");
        std::fs::write(&song, b"the listener's bytes").unwrap();
        let card = Mounted::of(&Found::new(card_volume(&dir), card_disk())).unwrap();

        let mut file = card.open_read("/music/Artist/01.mp3").unwrap();
        let mut back = Vec::new();
        file.seek(SeekFrom::Start(4)).unwrap();
        file.read_to_end(&mut back).unwrap();
        assert_eq!(back, b"listener's bytes");
        assert!(file.write_all(b"x").is_err(), "nothing is written through it");
        // It keeps no twin: one beside its file is none of its doing.
        let twin = dir.join("music/Artist/._01.mp3");
        std::fs::write(&twin, macos::made_up_twin()).unwrap();
        drop(file);
        assert!(twin.exists());
        assert_eq!(std::fs::read(&song).unwrap(), b"the listener's bytes");
        assert!(card.open_read("/music/none.mp3").is_err());
        assert!(card.open_read("/music/../escape").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every entry below `dir`, by its path from it.
    #[cfg(target_os = "macos")]
    fn entries(dir: &Path) -> Vec<String> {
        let mut names = Vec::new();
        let mut folders = vec![dir.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    folders.push(entry.path());
                }
                let path = entry.path();
                names.push(path.strip_prefix(dir).unwrap().to_string_lossy().into_owned());
            }
        }
        names.sort();
        names
    }

    /// The twins are written here by hand at the moment macOS would write
    /// them: a test's own process is seldom one it marks, and its folder
    /// stores extended attributes.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mounted_cards_writes_take_their_twins_away_and_leave_the_listeners() {
        let dir = std::env::temp_dir().join(format!("mstream-card-twins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("music/Artist")).unwrap();
        let card = Mounted::of(&Found::new(card_volume(&dir), card_disk())).unwrap();
        let bytes = macos::made_up_twin();
        let twin = |at: &str| std::fs::write(dir.join(at), &bytes).unwrap();
        let there = |at: &str| dir.join(at).exists();

        // A folder made: its twin goes with the making. In `/.mstream` one
        // that was there goes too; elsewhere that one is the listener's.
        twin("._.mstream");
        card.mkdir("/.mstream").unwrap();
        assert!(there("._.mstream"), "at the card's root, and there before");
        twin(".mstream/._stage");
        twin("music/._Album");
        card.mkdir("/.mstream/stage").unwrap();
        card.mkdir("/music/Album").unwrap();
        assert!(!there(".mstream/._stage") && there("music/._Album"));

        // A file made, truncated and flushed: its twin goes at the close,
        // and no rename finds one to take along.
        let mut file = card.create("/.mstream/stage/00000000.tmp").unwrap();
        twin(".mstream/stage/._00000000.tmp");
        file.write_all(b"bytes and more").unwrap();
        file.set_len(5).unwrap();
        file.sync().unwrap();
        assert!(there(".mstream/stage/._00000000.tmp"), "while it is open");
        drop(file);
        assert!(!there(".mstream/stage/._00000000.tmp"));
        card.rename("/.mstream/stage/00000000.tmp", "/music/Album/01.mp3").unwrap();
        assert_eq!(card.read("/music/Album/01.mp3", 99).unwrap(), Some(b"bytes".to_vec()));

        // A file opened to write: the twin it brings goes, the one the
        // listener's Mac gave their file stays.
        std::fs::write(dir.join("music/Artist/02.mp3"), b"theirs").unwrap();
        twin("music/Artist/._02.mp3");
        drop(card.open("/music/Artist/02.mp3").unwrap());
        assert!(there("music/Artist/._02.mp3"));
        let mut file = card.open("/music/Album/01.mp3").unwrap();
        twin("music/Album/._01.mp3");
        file.write_all(b"B").unwrap();
        drop(file);
        assert!(!there("music/Album/._01.mp3"));
        assert_eq!(card.read("/music/Album/01.mp3", 99).unwrap(), Some(b"Bytes".to_vec()));

        // run.lock: its twin goes when the lock is let go.
        let mut lock = card.lock_file("/.mstream/run.lock").unwrap();
        twin(".mstream/._run.lock");
        assert!(lock.try_lock().unwrap());
        lock.replace(b"{}").unwrap();
        drop(lock);
        assert!(!there(".mstream/._run.lock") && there(".mstream/run.lock"));

        let twins = |path: &String| path.rsplit('/').next().is_some_and(|n| n.starts_with("._"));
        let left: Vec<String> = entries(&dir).into_iter().filter(twins).collect();
        assert_eq!(left, ["._.mstream", "music/._Album", "music/Artist/._02.mp3"], "the listener's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same on a real volume, where macOS writes the twins itself. It
    /// needs a volume that stores no extended attributes (FAT32, exFAT: a
    /// card, or a disk image of one) and a process macOS marks, which one
    /// started from a downloaded terminal or editor is:
    ///
    /// ```text
    /// MSTREAM_TWIN_VOLUME=/Volumes/CARD cargo test --locked -- --ignored on_a_real_volume
    /// ```
    ///
    /// It works in a folder of its own on the volume, and takes it away.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "needs a FAT or exFAT volume and a process macOS marks; see the doc comment"]
    fn on_a_real_volume_a_marked_process_leaves_no_twin() {
        let volume = std::env::var_os("MSTREAM_TWIN_VOLUME");
        let volume = volume.expect("MSTREAM_TWIN_VOLUME names the volume");
        let dir = Path::new(&volume).join(format!("mstream-twin-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // What this checks has to be there to see: a plain write leaves a
        // twin. None: the volume stores attributes, or macOS doesn't mark
        // this process.
        std::fs::write(dir.join("plain.txt"), b"plain").unwrap();
        let marked = dir.join("._plain.txt").exists();
        std::fs::remove_file(dir.join("plain.txt")).unwrap();
        if !marked {
            let _ = std::fs::remove_dir_all(&dir);
            panic!("a plain write left no twin on this volume: there is nothing to check");
        }

        let card = Mounted::of(&Found::new(card_volume(&dir), card_disk())).unwrap();
        for folder in ["/.mstream", "/.mstream/stage", "/music", "/music/Artist"] {
            card.mkdir(folder).unwrap();
        }
        let mut lock = card.lock_file("/.mstream/run.lock").unwrap();
        assert!(lock.try_lock().unwrap());
        lock.replace(b"{}").unwrap();
        let mut file = card.create("/.mstream/stage/00000000.tmp").unwrap();
        file.write_all(&[7; 100_000]).unwrap();
        file.set_len(50_000).unwrap();
        file.sync().unwrap();
        drop(file);
        card.rename("/.mstream/stage/00000000.tmp", "/music/Artist/01.mp3").unwrap();
        let mut file = card.open_read("/music/Artist/01.mp3").unwrap();
        let mut back = Vec::new();
        file.read_to_end(&mut back).unwrap();
        assert_eq!(back.len(), 50_000);
        drop(file);
        let mut file = card.open("/music/Artist/01.mp3").unwrap();
        file.set_len(40_000).unwrap();
        drop(file);
        card.delete("/.mstream/run.lock").unwrap();
        drop(lock);

        let left = entries(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        let whole = [".mstream", ".mstream/stage", "music", "music/Artist", "music/Artist/01.mp3"];
        assert_eq!(left, whole, "what the writes made, and no twin of any of it");
    }
}
