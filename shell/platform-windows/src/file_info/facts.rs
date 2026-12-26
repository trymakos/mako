//! What the window tells of a file, and reading it: at once what costs nothing, the rest on the
//! side, as it comes.

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use finder_core::{FileEntry, FileKind, LocalDateTime, Programs, TagColor, TagStore, unix_secs_to_local_datetime};
use shell_core::IconBitmap;
use shell_core::i18n::format::{format_bytes_compact, format_day_month, format_percent, month_in_a_sentence};
use shell_core::i18n::{Language, active_language, fill, finder_strings, space_strings, ui_strings};
use shell_ports::{DriveVolume, FileIconPort, FilesystemPort, FsEntryRaw};
use windows::Win32::Foundation::{HANDLE, PROPERTYKEY};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAGS_AND_ATTRIBUTES, FILE_FULL_DIR_INFO, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0,
    FILE_LIST_DIRECTORY, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileFullDirectoryInfo, FileFullDirectoryRestartInfo, FileIdType,
    FileStandardInfo, GetFileAttributesW, GetFileInformationByHandle, GetFileInformationByHandleEx,
    GetFinalPathNameByHandleW, INVALID_FILE_ATTRIBUTES, OpenFileById, SetFileAttributesW,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::PropertiesSystem::{
    GPS_DEFAULT, IPropertyStore, PDFF_DEFAULT, PSFormatForDisplayAlloc, PSGetPropertyKeyFromName,
    SHGetPropertyStoreFromParsingName,
};
use windows::core::{HSTRING, PCWSTR};

use super::layout::MOST_PROGRAMS;
use super::permissions::{self, Access};
use crate::app_window::AppWakeHandle;
use crate::desktop::shell_open;
use crate::finder_fs::{Win32FileIconProvider, Win32Filesystem, local_utc_offset_secs, unix_secs};
use crate::tracker::ComStaGuard;

/// One thing told: what it is called, and what it is.
pub(super) type Fact = (&'static str, String);

/// One thing told in a card of its own: what it is called, what it is, and a little more of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Tile {
    pub(super) label: &'static str,
    pub(super) value: String,
    pub(super) note: String,
    /// What is copied of it.
    pub(super) whole: String,
}

impl Tile {
    fn new(label: &'static str, value: String, note: String) -> Self {
        let whole = if note.is_empty() { value.clone() } else { format!("{value}, {note}") };
        Self { label, value, note, whole }
    }
}

/// How much is in a file, a folder or several of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Size {
    pub(super) bytes: u64,
    /// What it takes of the disk, which goes by whole pieces and may be compressed.
    pub(super) on_disk: u64,
    pub(super) items: u64,
    /// How many of those are folders.
    pub(super) folders: u64,
    /// Whether that is all of it.
    pub(super) done: bool,
}

/// What is read on the side, as it comes.
pub(super) enum Found {
    /// The icon it has of its own, or that it has none any more.
    Icon(Option<IconBitmap>),
    Programs(Programs),
    /// The icon of the program called so.
    Program(String, Option<IconBitmap>),
    Picture(IconBitmap, Option<(u32, u32)>),
    /// What only its own kind has: its duration, its authors.
    More(Vec<Fact>),
    /// A program's version and whose it is, which go with the rest of what is general.
    Version(Vec<Fact>),
    Size(Size),
    Access(Option<Access>),
    /// Who can be added to the list of who may do what with it.
    People(Vec<permissions::Rule>),
    /// What could not be done, and why.
    Trouble(String),
    /// Something changed in the folder it is in, or in what is kept of it.
    Around,
    /// How Mako looks was changed.
    Look,
}

/// All that the window knows.
pub(super) struct Info {
    pub(super) entries: Vec<FileEntry>,
    pub(super) disk: Option<DriveVolume>,
    /// The folders it is in, from the disk on, by the names they are read by.
    pub(super) place: Vec<String>,
    /// `None` where only some of several are.
    pub(super) locked: Option<bool>,
    pub(super) hidden: Option<bool>,
    pub(super) tags: Vec<TagColor>,
    pub(super) icon: Option<IconBitmap>,
    pub(super) picture: Option<IconBitmap>,
    pub(super) natural: Option<(u32, u32)>,
    pub(super) more: Vec<Fact>,
    pub(super) version: Vec<Fact>,
    /// The programs that open it.
    pub(super) programs: Programs,
    /// The one chosen for it alone.
    pub(super) program: Option<String>,
    pub(super) program_icons: Vec<(String, IconBitmap)>,
    pub(super) size: Option<Size>,
    pub(super) access: Option<Access>,
    /// What takes time is still being read.
    pub(super) reading: bool,
}

impl Info {
    pub(super) fn new(entries: Vec<FileEntry>, disk: Option<DriveVolume>) -> Self {
        Self {
            entries,
            disk,
            place: Vec::new(),
            locked: Some(false),
            hidden: Some(false),
            tags: Vec::new(),
            icon: None,
            picture: None,
            natural: None,
            more: Vec::new(),
            version: Vec::new(),
            programs: Programs::default(),
            program: None,
            program_icons: Vec::new(),
            size: None,
            access: None,
            reading: false,
        }
    }

    /// The one thing the window is about, when it is about one.
    pub(super) fn only(&self) -> Option<&FileEntry> {
        if let [entry] = self.entries.as_slice() { Some(entry) } else { None }
    }

    pub(super) fn paths(&self) -> Vec<PathBuf> {
        self.entries.iter().map(|entry| entry.path.clone()).collect()
    }

    pub(super) fn name(&self) -> String {
        match (&self.disk, self.only()) {
            (Some(disk), _) => disk.display_name.clone(),
            (None, Some(entry)) => entry.name.clone(),
            (None, None) => items(self.entries.len() as u64),
        }
    }

    pub(super) fn title(&self) -> String {
        fill(finder_strings().info_of, &[&self.name()])
    }

    /// Whether all of them are files that open with the same programs.
    pub(super) fn one_kind(&self) -> bool {
        let extension = &self.entries[0].extension;
        self.disk.is_none() && self.entries.iter().all(|entry| !entry.is_dir && entry.extension == *extension)
    }

    /// What opens it now.
    pub(super) fn opens_with(&self) -> Option<&String> {
        let chosen = self.program.as_ref().filter(|name| self.programs.contains(name));
        chosen.or(self.programs.usual())
    }

    /// Those of the programs that are told, by their place among all, the one that opens it among them.
    pub(super) fn programs_shown(&self) -> Vec<usize> {
        let mut shown: Vec<usize> = (0..self.programs.len().min(MOST_PROGRAMS)).collect();
        let now = self.opens_with().and_then(|name| self.programs.iter().position(|one| one == name));
        if let (Some(now), Some(last)) = (now, shown.last_mut())
            && now > *last
        {
            *last = now;
        }
        shown
    }

    /// The folder all of them are in. Several things are in the same one, unless a search found them.
    pub(super) fn home(&self) -> Option<&Path> {
        let mut homes = self.entries.iter().map(|entry| entry.path.parent());
        let home = homes.next().flatten()?;
        homes.all(|other| other == Some(home)).then_some(home)
    }

    fn has_folders(&self) -> bool {
        self.entries.iter().any(|entry| entry.is_dir)
    }

    fn kinds(&self) -> String {
        let mut kinds: Vec<&str> = self.entries.iter().map(|entry| entry.kind_label.as_str()).collect();
        kinds.sort_unstable();
        kinds.dedup();
        kinds.join(", ")
    }

    /// How much there is, in short. Of what is still being measured, what was found by now.
    fn short_size(&self) -> String {
        match self.size {
            Some(size) => still(format_bytes_compact(size.bytes), size),
            None => finder_strings().info_measuring.to_owned(),
        }
    }

    /// The same to the byte, and what it takes of the disk.
    fn long_size(&self) -> String {
        let Some(size) = self.size else { return String::new() };
        let told = [&grouped(size.bytes) as &dyn std::fmt::Display, &format_bytes_compact(size.on_disk)];
        still(fill(finder_strings().info_on_disk, &told), size)
    }

    /// What is told under its name.
    pub(super) fn under_name(&self) -> String {
        let t = finder_strings();
        let (kind, much) = match (&self.disk, self.size) {
            (Some(disk), _) => (disk.format.clone(), fill(t.info_free, &[&format_bytes_compact(disk.free_bytes)])),
            (None, Some(size)) if self.only().is_some_and(|entry| entry.is_dir) => (self.kinds(), items_told(size.items)),
            (None, _) => (self.kinds(), self.short_size()),
        };
        match self.only() {
            _ if kind.is_empty() => much,
            // The kinds of several may not all fit: how much they are comes before.
            None if self.disk.is_none() => format!("{much} \u{B7} {kind}"),
            _ => format!("{kind} \u{B7} {much}"),
        }
    }

    /// Of a disk, how much is used in words, and as a part of all.
    pub(super) fn space(&self) -> Option<(String, f32)> {
        let disk = self.disk.as_ref().filter(|disk| disk.total_bytes > 0)?;
        let used = disk.total_bytes.saturating_sub(disk.free_bytes);
        let told = [&format_bytes_compact(used) as &dyn std::fmt::Display, &format_bytes_compact(disk.total_bytes)];
        Some((fill(finder_strings().info_used_of, &told), used as f32 / disk.total_bytes as f32))
    }

    /// What the kind of a file has to say of itself first: how large a picture is, how long a film.
    fn of_its_kind(&self) -> Option<Tile> {
        let (t, entry) = (finder_strings(), self.only()?);
        let told = |label: &str| self.more.iter().find(|(one, _)| *one == label).map(|(_, value)| value.clone());
        if FileKind::is_previewable_image(&entry.extension) {
            let size = self.dimensions().or_else(|| self.reading.then(|| "\u{2026}".to_owned()))?;
            return Some(Tile::new(t.preview_dimensions, size, told(t.info_resolution).unwrap_or_default()));
        }
        if let Some(duration) = told(t.info_duration) {
            return Some(Tile::new(t.info_duration, duration, self.dimensions().unwrap_or_default()));
        }
        told(t.info_pages).map(|pages| Tile::new(t.info_pages, pages, String::new()))
    }

    fn dimensions(&self) -> Option<String> {
        // Thin spaces, which a line is not broken at.
        self.natural.map(|(w, h)| format!("{w}\u{202F}\u{D7}\u{202F}{h}"))
    }

    /// What is told first, each in a card.
    pub(super) fn tiles(&self) -> Vec<Tile> {
        let t = finder_strings();
        let mut tiles = Vec::new();
        if let Some(disk) = &self.disk {
            let part = if disk.total_bytes == 0 { 0.0 } else { disk.free_bytes as f64 / disk.total_bytes as f64 };
            let part = format_percent(&format!("{:.0}", part * 100.0), active_language());
            tiles.push(Tile::new(t.capacity, format_bytes_compact(disk.total_bytes), disk.format.clone()));
            let free = fill(t.info_free_part, &[&part]);
            tiles.push(Tile::new(t.disk_available, format_bytes_compact(disk.free_bytes), free));
        } else {
            let bytes = self.size.map(|size| fill(t.info_bytes, &[&grouped(size.bytes)])).unwrap_or_default();
            tiles.push(Tile::new(t.size, self.short_size(), bytes));
            if self.has_folders() || self.entries.len() > 1 {
                let (count, inside) = self.size.map_or_else(Default::default, |size| {
                    let folders = match size.folders {
                        0 => String::new(),
                        1 => t.info_in_folder.to_owned(),
                        some => fill(t.info_in_folders, &[&grouped(some)]),
                    };
                    (still(grouped(size.items), size), folders)
                });
                let count = if count.is_empty() { "\u{2026}".to_owned() } else { count };
                tiles.push(Tile::new(t.info_items, count, inside));
            }
            tiles.extend(self.of_its_kind());
        }
        if let Some(entry) = self.only() {
            for (label, at) in [(t.created, entry.created_unix_secs), (t.modified, entry.modified_unix_secs)] {
                if let Some((day, hour)) = date_near(at) {
                    tiles.push(Tile { whole: date(at), ..Tile::new(label, day, hour) });
                }
            }
        }
        tiles
    }

    /// The rest of what is known.
    pub(super) fn details(&self) -> Vec<Fact> {
        let t = finder_strings();
        if let Some(disk) = &self.disk {
            let used = disk.total_bytes.saturating_sub(disk.free_bytes);
            return known(vec![(t.kind, self.kinds()), (t.disk_used, fill(t.info_bytes, &[&grouped(used)]))]);
        }
        let mut facts = vec![(t.size, self.long_size())];
        let Some(entry) = self.only() else {
            facts.insert(0, (t.kind, self.kinds()));
            return known(facts);
        };
        // What a card tells is not told twice.
        let first = self.of_its_kind().map(|tile| tile.label);
        let picture = first == Some(t.preview_dimensions);
        let there = |label: &str| Some(label) == first || picture && label == t.info_resolution;
        facts.extend(self.version.iter().chain(&self.more).filter(|(label, _)| !there(label)).cloned());
        facts.push((t.info_opened, date(entry.accessed_unix_secs)));
        known(facts)
    }

    /// Reads again what costs nothing: dates, whether it is locked, its tags.
    pub(super) fn refresh(&mut self, tags: &Path) {
        if self.disk.is_none() {
            let paths = self.paths();
            self.entries = paths.iter().map(|path| super::entry_of(path)).collect();
            let all = |which: fn((bool, bool)) -> bool| {
                let mut each = paths.iter().map(|path| which(flags(path)));
                let first = each.next()?;
                each.all(|other| other == first).then_some(first)
            };
            (self.locked, self.hidden) = (all(|(locked, _)| locked), all(|(_, hidden)| hidden));
        }
        self.read_tags(&TagStore::load_or_default(tags));
    }

    /// The tags all of them have, and what else is kept beside those.
    pub(super) fn read_tags(&mut self, store: &TagStore) {
        let mut each = self.entries.iter().map(|entry| store.tags_for(&entry.path));
        let mut tags = each.next().unwrap_or_default();
        for other in each {
            tags.retain(|tag| other.contains(tag));
        }
        self.tags = tags;
        let mut chosen = self.entries.iter().map(|entry| store.program_for(&entry.path));
        let first = chosen.next().flatten();
        self.program = first.filter(|_| chosen.all(|other| other == first)).map(str::to_owned);
    }
}

/// `told`, with a sign that there is more to come where `size` is not all of it yet.
fn still(told: String, size: Size) -> String {
    if size.done { told } else { format!("{told}\u{2026}") }
}

fn known(mut facts: Vec<Fact>) -> Vec<Fact> {
    facts.retain(|(_, value)| !value.is_empty());
    facts
}

pub(super) fn items(count: u64) -> String {
    let t = finder_strings();
    if count == 1 { t.one_item.to_string() } else { fill(t.items, &[&count]) }
}

fn items_told(count: u64) -> String {
    let t = finder_strings();
    if count == 1 { t.one_item.to_string() } else { fill(t.items, &[&grouped(count)]) }
}

/// `number` with its thousands apart, as the active language writes it.
pub(super) fn grouped(number: u64) -> String {
    let mark = match active_language() {
        Language::EnUs => ',',
        Language::FrFr => '\u{A0}',
        _ => '.',
    };
    let digits = number.to_string();
    let mut text = String::new();
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            text.push(mark);
        }
        text.push(digit);
    }
    text
}

/// In full. Empty when it is not known.
fn date(at: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    let at = unix_secs_to_local_datetime(at, local_utc_offset_secs());
    let language = active_language();
    let month = ui_strings(language).months_short[usize::from(at.month.clamp(1, 12)) - 1];
    let time = format!("{:02}:{:02}", at.hour, at.minute);
    fill(finder_strings().info_date, &[&month_in_a_sentence(month, language), &at.day, &at.year, &time])
}

/// The day, by its name when it was so little ago, and the time. Nothing when it is not known.
fn date_near(at: i64) -> Option<(String, String)> {
    let offset = local_utc_offset_secs();
    let now = unix_secs_to_local_datetime(unix_secs(Some(SystemTime::now())), offset);
    (at > 0).then(|| day_told(unix_secs_to_local_datetime(at, offset), now))
}

fn day_told(at: LocalDateTime, now: LocalDateTime) -> (String, String) {
    let (t, language) = (finder_strings(), active_language());
    let time = format!("{:02}:{:02}", at.hour, at.minute);
    match now.days_since_epoch() - at.days_since_epoch() {
        0 => (t.group_today.to_owned(), time),
        1 => (t.group_yesterday.to_owned(), time),
        _ => {
            let month = ui_strings(language).months_short[usize::from(at.month.clamp(1, 12)) - 1];
            let day = format_day_month(at.day, &month_in_a_sentence(month, language), language);
            (day, if at.year == now.year { time } else { format!("{}, {time}", at.year) })
        }
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Whether `path` is locked and whether it is hidden.
pub(super) fn flags(path: &Path) -> (bool, bool) {
    let path = wide(path);
    // SAFETY: `path` ends in a zero and outlives the call.
    let bits = unsafe { GetFileAttributesW(PCWSTR(path.as_ptr())) };
    let has = |flag: FILE_FLAGS_AND_ATTRIBUTES| bits != INVALID_FILE_ATTRIBUTES && bits & flag.0 != 0;
    // Windows marks a folder so when it has an icon of its own, which locks nothing.
    let folder = has(FILE_ATTRIBUTE_DIRECTORY);
    (has(FILE_ATTRIBUTE_READONLY) && !folder, has(FILE_ATTRIBUTE_HIDDEN))
}

/// Turns `flag` of `path` on or off, and leaves the others as they are.
pub(super) fn set_flag(path: &Path, flag: FILE_FLAGS_AND_ATTRIBUTES, on: bool) -> bool {
    let path = wide(path);
    // SAFETY: `path` ends in a zero and outlives both calls.
    unsafe {
        let bits = GetFileAttributesW(PCWSTR(path.as_ptr()));
        if bits == INVALID_FILE_ATTRIBUTES {
            return false;
        }
        let bits = if on { bits | flag.0 } else { bits & !flag.0 };
        let bits = if bits == 0 { FILE_ATTRIBUTE_NORMAL.0 } else { bits };
        SetFileAttributesW(PCWSTR(path.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(bits)).is_ok()
    }
}

pub(crate) fn entry_of(path: &Path) -> FileEntry {
    let meta = std::fs::metadata(path).ok();
    let is_dir = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
    let at = |time: fn(&std::fs::Metadata) -> std::io::Result<SystemTime>| {
        unix_secs(meta.as_ref().and_then(|meta| time(meta).ok()))
    };
    let extension = path.extension().filter(|_| !is_dir);
    let raw = FsEntryRaw {
        name: path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
        path: path.to_path_buf(),
        is_dir,
        is_hidden: false,
        is_system: false,
        is_symlink: false,
        size_bytes: meta.as_ref().filter(|_| !is_dir).map_or(0, std::fs::Metadata::len),
        modified_unix_secs: at(std::fs::Metadata::modified),
        created_unix_secs: at(std::fs::Metadata::created),
        accessed_unix_secs: at(std::fs::Metadata::accessed),
        extension: extension.map(|ext| ext.to_string_lossy().to_ascii_lowercase()).unwrap_or_default(),
    };
    FileEntry::from_raw(raw, Vec::new())
}

/// A disk, with when it was made and changed, which the list of them does not have.
pub(super) fn entry_of_disk(disk: &DriveVolume) -> FileEntry {
    let there = entry_of(&disk.root_path);
    FileEntry {
        created_unix_secs: there.created_unix_secs,
        modified_unix_secs: there.modified_unix_secs,
        ..FileEntry::from_drive(disk)
    }
}

/// The folders `path` is in, with its disk by the name Mako gives it.
pub(super) fn place_of(path: &Path, disks: &[DriveVolume]) -> Vec<String> {
    let mut folders: Vec<&Path> = path.ancestors().skip(1).collect();
    folders.reverse();
    let name = |folder: &&Path| match folder.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => {
            let disk = disks.iter().find(|disk| disk.root_path == **folder);
            disk.map_or_else(|| folder.to_string_lossy().into_owned(), |disk| disk.display_name.clone())
        }
    };
    folders.iter().map(name).collect()
}

/// A file by the number its disk knows it by, to find it again after it was renamed or moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FileId(i64);

fn open_to_look(path: &Path) -> Option<std::fs::File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)
        .ok()
}

impl FileId {
    pub(super) fn of(path: &Path) -> Option<Self> {
        let file = open_to_look(path)?;
        let mut told = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: The file is open while it is asked.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &raw mut told) }.ok()?;
        Some(Self((i64::from(told.nFileIndexHigh) << 32) | i64::from(told.nFileIndexLow)))
    }

    /// Where the file is now, when it is still on the disk `beside` is on.
    pub(super) fn find(self, beside: &Path) -> Option<PathBuf> {
        use std::os::windows::io::FromRawHandle;
        let disk = open_to_look(beside)?;
        let id = FILE_ID_DESCRIPTOR {
            dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: FileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: self.0 },
        };
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let mut place = [0u16; 1024];
        // SAFETY: The file it opens is closed when dropped, and `place` is as long as told.
        let length = unsafe {
            let disk = HANDLE(disk.as_raw_handle());
            let rights = FILE_READ_ATTRIBUTES.0;
            let file = OpenFileById(disk, &raw const id, rights, share, None, FILE_FLAG_BACKUP_SEMANTICS).ok()?;
            let file = std::fs::File::from_raw_handle(file.0);
            GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut place, FILE_NAME_NORMALIZED) as usize
        };
        let place = String::from_utf16_lossy(place.get(..length).filter(|place| !place.is_empty())?);
        let place = match place.strip_prefix(r"\\?\UNC\") {
            Some(shared) => format!(r"\\{shared}"),
            None => place.trim_start_matches(r"\\?\").to_owned(),
        };
        // What went to the Recycle Bin is still a file, by a name that is nobody's.
        let gone = place.to_ascii_lowercase().contains(r"\$recycle.bin\");
        (!gone).then(|| PathBuf::from(place))
    }
}

/// What a file takes of its disk.
fn on_disk(path: &Path) -> Option<u64> {
    let file = open_to_look(path)?;
    let mut told = FILE_STANDARD_INFO::default();
    let size = size_of::<FILE_STANDARD_INFO>() as u32;
    // SAFETY: `told` is what is asked for, and as long as told.
    unsafe {
        let file = HANDLE(file.as_raw_handle());
        GetFileInformationByHandleEx(file, FileStandardInfo, (&raw mut told).cast(), size)
    }
    .ok()?;
    u64::try_from(told.AllocationSize).ok()
}

/// Tells `each` of what is in `folder`: its name, whether it is a folder to look into, and its
/// bytes, those it has and those it takes. Many at a time, which is all the disk is asked. Links
/// are not followed.
fn look_into(folder: &Path, room: &mut Vec<u64>, mut each: impl FnMut(&[u16], bool, u64, u64)) {
    const NAME_SURROGATE: u32 = 0x2000_0000;
    let open = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(folder);
    let Ok(open) = open else { return };
    room.resize(8192, 0);
    let bytes = size_of_val(room.as_slice());
    let mut class = FileFullDirectoryRestartInfo;
    // SAFETY: `room` is as long as told, and each entry is where the one before says.
    unsafe {
        let handle = HANDLE(open.as_raw_handle());
        while GetFileInformationByHandleEx(handle, class, room.as_mut_ptr().cast(), bytes as u32).is_ok() {
            class = FileFullDirectoryInfo;
            let mut at = room.as_ptr().cast::<u8>();
            loop {
                let entry = &*at.cast::<FILE_FULL_DIR_INFO>();
                let letters = entry.FileNameLength as usize / 2;
                let name = std::slice::from_raw_parts((&raw const entry.FileName).cast::<u16>(), letters);
                if name != [46] && name != [46, 46] {
                    let has = |flag: FILE_FLAGS_AND_ATTRIBUTES| entry.FileAttributes & flag.0 != 0;
                    let link = has(FILE_ATTRIBUTE_REPARSE_POINT) && entry.EaSize & NAME_SURROGATE != 0;
                    let (length, takes) = (entry.EndOfFile.max(0) as u64, entry.AllocationSize.max(0) as u64);
                    each(name, has(FILE_ATTRIBUTE_DIRECTORY) && !link, length, takes);
                }
                if entry.NextEntryOffset == 0 {
                    break;
                }
                at = at.add(entry.NextEntryOffset as usize);
            }
        }
    }
}

/// Adds up all that is in `roots`, however deep, and tells of it a few times a second.
pub(super) fn measure(roots: &[PathBuf], mut tell: impl FnMut(Size) -> bool) {
    use std::os::windows::ffi::OsStringExt;
    let (mut size, mut told) = (Size::default(), Instant::now());
    let (mut folders, mut room) = (Vec::new(), Vec::new());
    for root in roots {
        match std::fs::symlink_metadata(root) {
            Ok(meta) if meta.is_dir() => folders.push(root.clone()),
            Ok(meta) => {
                size.bytes += meta.len();
                size.on_disk += on_disk(root).unwrap_or(meta.len());
                size.items += 1;
            }
            Err(_) => {}
        }
    }
    while let Some(folder) = folders.pop() {
        look_into(&folder, &mut room, |name, is_folder, length, takes| {
            size.items += 1;
            if is_folder {
                size.folders += 1;
                folders.push(folder.join(std::ffi::OsString::from_wide(name)));
            } else {
                size.bytes += length;
                size.on_disk += takes;
            }
        });
        if told.elapsed() >= Duration::from_millis(200) {
            told = Instant::now();
            if !tell(size) {
                return;
            }
        }
    }
    size.done = true;
    tell(size);
}

/// Where a file from the internet came from, which the program that brought it wrote beside it.
fn came_from(path: &Path) -> Option<String> {
    let mut beside = path.as_os_str().to_owned();
    beside.push(":Zone.Identifier");
    let text = std::fs::read(beside).ok()?;
    let text = String::from_utf8_lossy(&text);
    let of = |key: &str| {
        let line = text.lines().find_map(|line| line.trim().strip_prefix(key)?.strip_prefix('='))?;
        // What is not an address says nothing to anyone.
        let address = line.split_once("://").is_some_and(|(kind, rest)| kind.starts_with("http") && !rest.is_empty());
        address.then(|| line.to_owned())
    };
    let mut from: Vec<String> = [of("HostUrl"), of("ReferrerUrl")].into_iter().flatten().collect();
    from.dedup();
    (!from.is_empty()).then(|| from.join(", "))
}

/// What Windows reads of a file by its kind, already in words.
struct Properties(IPropertyStore);

impl Properties {
    fn of(path: &Path) -> Option<Self> {
        // SAFETY: Opens it to read, on a thread with COM.
        unsafe { SHGetPropertyStoreFromParsingName(&HSTRING::from(path.as_os_str()), None, GPS_DEFAULT) }.ok().map(Self)
    }

    fn read(&self, name: &str) -> String {
        let mut key = PROPERTYKEY::default();
        // SAFETY: The value outlives the call that reads it, and the text is freed once read.
        let text = unsafe {
            PSGetPropertyKeyFromName(&HSTRING::from(name), &raw mut key)
                .and_then(|()| self.0.GetValue(&raw const key))
                .and_then(|value| PSFormatForDisplayAlloc(&raw const key, &raw const value, PDFF_DEFAULT))
                .map(|text| {
                    let read = text.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(text.0.cast_const().cast()));
                    read
                })
        };
        // Windows marks which way numbers are read, which shows as nothing or as a box.
        let marks = |letter: char| matches!(letter, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}') || letter.is_control();
        text.unwrap_or_default().replace(marks, "").trim().to_owned()
    }
}

/// What a file of this kind has to say that others do not.
fn read_more(entry: &FileEntry) -> Vec<Fact> {
    let t = finder_strings();
    let mut facts = Vec::new();
    if let Some(told) = Properties::of(&entry.path).filter(|_| !entry.is_dir) {
        let picture = FileKind::is_previewable_image(&entry.extension);
        let film = FileKind::is_previewable_film(&entry.extension);
        let asked: &[Fact] = &if picture {
            vec![(t.info_resolution, "System.Image.HorizontalResolution".to_owned())]
        } else {
            let sound = !film && !told.read("System.Media.Duration").is_empty();
            let mut asked = vec![(t.info_title, "System.Title".to_owned())];
            asked.push((t.info_authors, if sound { "System.Music.Artist" } else { "System.Author" }.to_owned()));
            asked.push((t.info_album, "System.Music.AlbumTitle".to_owned()));
            asked.push((t.info_duration, "System.Media.Duration".to_owned()));
            asked.push((t.info_channels, "System.Audio.ChannelCount".to_owned()));
            asked.push((t.info_sample_rate, "System.Audio.SampleRate".to_owned()));
            if !FileKind::is_previewable_pdf(&entry.extension) {
                asked.push((t.info_pages, "System.Document.PageCount".to_owned()));
            }
            asked
        };
        facts.extend(asked.iter().map(|(label, name)| (*label, told.read(name))));
        if picture && let Some((colours, clear)) = shell_open::picture_colours(&entry.path) {
            let yes = space_strings(active_language());
            facts.push((t.info_color_space, colours.told().to_owned()));
            facts.push((t.info_alpha, if clear { yes.yes } else { yes.no }.to_owned()));
        }
    }
    facts.push((t.info_from, came_from(&entry.path).unwrap_or_default()));
    known(facts)
}

fn read_version(entry: &FileEntry) -> Vec<Fact> {
    let t = finder_strings();
    match entry.extension.as_str() {
        "exe" | "dll" | "msi" | "sys" => {
            let Some(told) = Properties::of(&entry.path) else { return Vec::new() };
            known(vec![
                (t.info_version, told.read("System.FileVersion")),
                (t.info_copyright, told.read("System.Copyright")),
            ])
        }
        "lnk" => {
            let original = shell_open::original_of(&entry.path);
            known(vec![(t.info_original, original.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default())])
        }
        _ => Vec::new(),
    }
}

/// The pixels of a program's icon at `scale`.
pub(super) fn program_side(scale: f32) -> u32 {
    super::layout::whole(super::layout::SIGN, scale) as u32
}

/// Tells the window of what was found, and wakes it.
#[derive(Clone)]
pub(super) struct Teller {
    pub(super) tell: Sender<Found>,
    /// Once there is one: what takes time is read while it is being made.
    pub(super) window: Arc<OnceLock<AppWakeHandle>>,
}

impl Teller {
    /// Whether the window is still there to hear it.
    pub(super) fn say(&self, found: Found) -> bool {
        let heard = self.tell.send(found).is_ok();
        if let Some(window) = self.window.get() {
            window.wake();
        }
        heard
    }

    /// Does `work` on a thread of its own, called `name`.
    pub(super) fn aside(&self, name: &str, work: impl FnOnce(&Self) + Send + 'static) {
        let teller = self.clone();
        let _ = std::thread::Builder::new().name(name.to_owned()).spawn(move || {
            let _com = ComStaGuard::init();
            work(&teller);
        });
    }

    pub(super) fn measure(&self, entries: &[FileEntry]) {
        let roots: Vec<PathBuf> = entries.iter().map(|entry| entry.path.clone()).collect();
        self.aside("mako-info-size", move |teller| measure(&roots, |size| teller.say(Found::Size(size))));
    }

    pub(super) fn read_access(&self, paths: Vec<PathBuf>) {
        self.aside("mako-info-access", move |teller| {
            teller.say(Found::Access(permissions::read_all(&paths)));
        });
    }

    /// The programs that open `path`, and then the icon of each, `side` pixels large.
    pub(super) fn read_programs(&self, path: PathBuf, side: u32) {
        self.aside("mako-info-programs", move |teller| {
            let names = shell_open::programs(&path);
            teller.say(Found::Programs(names.clone()));
            for name in names.iter() {
                let icon = shell_open::program_icon(&path, name, side);
                if !teller.say(Found::Program(name.clone(), icon)) {
                    break;
                }
            }
        });
    }

    /// Reads on the side what takes time, with pictures as large as a window at `scale` has them.
    pub(super) fn look(&self, info: &Info, scale: f32) {
        let most = (super::layout::WIDTH * 2.0 * scale) as u32;
        if info.disk.is_none() {
            self.measure(&info.entries);
        }
        self.read_access(info.paths());
        if info.one_kind() {
            self.read_programs(info.entries[0].path.clone(), program_side(scale));
        }
        self.aside("mako-info-people", |teller| {
            teller.say(Found::People(permissions::people()));
        });
        let Some(entry) = info.only().filter(|_| info.disk.is_none()).cloned() else { return };
        self.aside("mako-info", move |teller| {
            // Programs have an icon of their own, and so has a folder that was given one.
            let icon = if entry.is_dir {
                super::icon::of_folder(&entry.path, 256)
            } else if matches!(entry.extension.as_str(), "exe" | "lnk" | "ico" | "url") {
                Win32FileIconProvider::new().get_path_icon(&entry.path, 256)
            } else {
                None
            };
            if icon.is_some() {
                teller.say(Found::Icon(icon));
            }
            teller.say(Found::Version(read_version(&entry)));
            let mut more = read_more(&entry);
            let files = Win32Filesystem;
            if FileKind::is_previewable_image(&entry.extension)
                && let Ok((picture, w, h)) = files.load_image_preview_with_size(&entry.path, most, most)
            {
                teller.say(Found::Picture(picture, Some((w, h))));
            } else if FileKind::is_previewable_film(&entry.extension)
                && let Ok((picture, w, h)) = files.load_film_still(&entry.path, most, most)
            {
                teller.say(Found::Picture(picture, Some((w, h))));
            } else if FileKind::is_previewable_pdf(&entry.extension)
                && let Ok((picture, pages)) = files.load_pdf_page_preview(&entry.path, 0, most, most)
            {
                teller.say(Found::Picture(picture, None));
                more.insert(0, (finder_strings().info_pages, pages.to_string()));
            }
            teller.say(Found::More(more));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::i18n::with_language;

    #[test]
    fn numbers_are_read_by_the_thousand() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_234_567), "1,234,567");
        with_language(Language::PtBr, || assert_eq!(grouped(1_234_567), "1.234.567"));
    }

    #[test]
    fn what_is_recent_goes_by_the_name_of_its_day() {
        let at = |year, month, day, hour, minute| LocalDateTime { year, month, day, hour, minute, second: 0 };
        let now = at(2026, 12, 26, 11, 5);
        let told = |at| {
            let (day, hour) = day_told(at, now);
            format!("{day} | {hour}")
        };
        with_language(Language::PtBr, || {
            assert_eq!(told(at(2026, 12, 26, 10, 54)), "Hoje | 10:54");
            assert_eq!(told(at(2026, 12, 25, 15, 30)), "Ontem | 15:30");
            assert_eq!(told(at(2026, 9, 7, 2, 57)), "7 set | 02:57");
            assert_eq!(told(at(2024, 9, 7, 2, 57)), "7 set | 2024, 02:57");
        });
        assert_eq!(told(at(2026, 12, 26, 10, 54)), "Today | 10:54");
        assert_eq!((date(0), date_near(0)), (String::new(), None));
    }

    #[test]
    fn a_disk_says_how_much_of_it_is_used() {
        let disk = DriveVolume {
            root_path: PathBuf::from(r"D:\"),
            total_bytes: 1000 << 30,
            free_bytes: 130 << 30,
            format: "NTFS".into(),
            ..DriveVolume::default()
        };
        let info = Info::new(vec![FileEntry::from_drive(&disk)], Some(disk));
        let (told, used) = info.space().unwrap();
        assert!(told.contains("870 GB") && told.contains("1000 GB"), "{told}");
        assert!((used - 0.87).abs() < 0.001);
        let tiles = info.tiles();
        assert_eq!((tiles[0].note.as_str(), tiles[1].note.as_str()), ("NTFS", "13% free"));
        assert!(info.under_name().starts_with("NTFS \u{B7} 130 GB"), "{}", info.under_name());
    }

    #[test]
    fn what_a_card_tells_is_not_among_the_details() {
        let mut info = Info::new(vec![entry_of(Path::new(r"C:\x\film.mp4"))], None);
        let t = finder_strings();
        info.natural = Some((1920, 1080));
        info.more = vec![(t.info_duration, "00:12:30".into()), (t.info_channels, "2".into())];
        let tile = info.tiles().into_iter().find(|tile| tile.label == t.info_duration).unwrap();
        assert_eq!((tile.value.as_str(), tile.note.contains("1920")), ("00:12:30", true));
        let labels: Vec<_> = info.details().into_iter().map(|(label, _)| label).collect();
        assert!(labels.contains(&t.info_channels) && !labels.contains(&t.info_duration));
    }

    #[test]
    fn a_picture_says_what_its_colours_are_made_of() {
        use shell_open::Colours;
        // One dot each: in colours, in colours that can be seen through, and in greys.
        let pictures = [
            ("89504e470d0a1a0a0000000d4948445200000001000000010802000000907753de0000000c4944415478da636064620600000e0007e99237d40000000049454e44ae426082", (Colours::Rgb, false)),
            ("89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c4890000000d4944415478da636064626601000019000b380454b40000000049454e44ae426082", (Colours::Rgb, true)),
            ("89504e470d0a1a0a0000000d49484452000000010000000108000000003a7e9b550000000a4944415478da63600700000900088dabb9010000000049454e44ae426082", (Colours::Gray, false)),
        ];
        let _com = ComStaGuard::init();
        for (n, (hex, told)) in pictures.into_iter().enumerate() {
            let path = std::env::temp_dir().join(format!("mako-info-colours-{}-{n}.png", std::process::id()));
            let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect();
            std::fs::write(&path, bytes).unwrap();
            let read = shell_open::picture_colours(&path);
            let _ = std::fs::remove_file(&path);
            assert_eq!(read, Some(told), "{n}");
        }
    }

    #[test]
    fn a_file_is_locked_and_hidden_and_let_go_again() {
        let path = std::env::temp_dir().join(format!("mako-info-{}.txt", std::process::id()));
        std::fs::write(&path, "x").unwrap();
        assert_eq!(flags(&path), (false, false));
        assert!(set_flag(&path, FILE_ATTRIBUTE_READONLY, true) && set_flag(&path, FILE_ATTRIBUTE_HIDDEN, true));
        assert_eq!(flags(&path), (true, true));
        assert!(set_flag(&path, FILE_ATTRIBUTE_READONLY, false) && set_flag(&path, FILE_ATTRIBUTE_HIDDEN, false));
        assert_eq!(flags(&path), (false, false));
        std::fs::remove_file(&path).unwrap();
        assert!(!set_flag(&path, FILE_ATTRIBUTE_READONLY, true), "there is no such file");
    }

    #[test]
    fn a_folder_is_measured_however_deep() {
        let root = std::env::temp_dir().join(format!("mako-info-{}", std::process::id()));
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("one.txt"), [0u8; 10]).unwrap();
        std::fs::write(root.join("a/b/two.txt"), vec![7u8; 9000]).unwrap();
        // More than one page of them.
        for n in 0..700 {
            std::fs::write(root.join("a").join(format!("a file with quite a long name, number {n}.txt")), "x").unwrap();
        }
        let mut last = Size::default();
        measure(std::slice::from_ref(&root), |size| {
            last = size;
            true
        });
        assert_eq!((last.bytes, last.items, last.folders, last.done), (9710, 704, 2, true));
        assert!(last.on_disk >= 9000, "it takes whole pieces of the disk: {}", last.on_disk);
        assert!(on_disk(&root.join("a/b/two.txt")).unwrap() >= 9000);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_file_is_found_again_by_its_new_name_and_not_once_it_is_gone() {
        let root = std::env::temp_dir().join(format!("mako-info-find-{}", std::process::id()));
        std::fs::create_dir_all(root.join("in")).unwrap();
        let (old, new) = (root.join("old.txt"), root.join("in").join("new.txt"));
        std::fs::write(&old, "x").unwrap();
        let id = FileId::of(&old).unwrap();
        std::fs::rename(&old, &new).unwrap();
        let found = id.find(&root).unwrap();
        assert_eq!(std::fs::canonicalize(found).unwrap(), std::fs::canonicalize(&new).unwrap());
        std::fs::remove_file(&new).unwrap();
        assert_eq!(id.find(&root), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_place_is_read_from_its_disk_on() {
        let disk = DriveVolume {
            root_path: PathBuf::from(r"D:\"),
            display_name: "Games (D:)".into(),
            ..DriveVolume::default()
        };
        assert_eq!(place_of(Path::new(r"D:\a\b\c.txt"), std::slice::from_ref(&disk)), ["Games (D:)", "a", "b"]);
        assert_eq!(place_of(Path::new(r"E:\c.txt"), &[disk]), [r"E:\"]);
    }

    #[test]
    fn where_a_file_came_from_is_read_beside_it() {
        let path = std::env::temp_dir().join(format!("mako-info-from-{}.txt", std::process::id()));
        std::fs::write(&path, "x").unwrap();
        assert_eq!(came_from(&path), None);
        let mut beside = path.as_os_str().to_owned();
        beside.push(":Zone.Identifier");
        std::fs::write(&beside, "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://a.test/\r\nHostUrl=https://a.test/b.txt\r\n").unwrap();
        assert_eq!(came_from(&path).as_deref(), Some("https://a.test/b.txt, https://a.test/"));
        std::fs::write(&beside, "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=about:internet\r\n").unwrap();
        assert_eq!(came_from(&path), None);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn what_opens_it_is_the_usual_program_until_another_is_chosen() {
        let mut info = Info::new(vec![entry_of(Path::new(r"C:\x\photo.png"))], None);
        assert!(info.opens_with().is_none() && info.programs_shown().is_empty());
        info.programs = Programs::new(Some("Photos".into()), ["Paint".into()]);
        assert_eq!(info.opens_with().map(String::as_str), Some("Photos"));
        info.program = Some("Paint".into());
        assert_eq!(info.opens_with().map(String::as_str), Some("Paint"));
        // One that is no longer there opens nothing.
        info.program = Some("Gone".into());
        assert_eq!(info.opens_with().map(String::as_str), Some("Photos"));
        // Of a kind that nobody chose one for, the first of them is not it.
        info.programs = Programs::new(None, ["Paint".into()]);
        assert!(info.opens_with().is_none() && info.programs_shown() == [0]);
        // Of many, only some are told, and always the one that opens it.
        info.programs = Programs::new(None, (0..20).map(|n| n.to_string()));
        info.program = Some("15".into());
        assert_eq!(info.programs_shown(), [0, 1, 2, 3, 4, 5, 15]);
    }
}
