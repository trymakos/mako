//! Who may read and who may write a file: the access list Windows keeps of it, told and changed as
//! the *Sharing & Permissions* of the Mac's window.
//!
//! What the Mac has as a privilege is a set of rights here. Rights that are none of its four are
//! told as custom, and only a choice of the person's takes their place. Taking a privilege away
//! never denies it to anyone: it drops what allowed it, so nobody is locked out by a group they
//! are in.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use shell_core::i18n::finder_strings;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSidToSidW, GetNamedSecurityInfoW, ProgressInvokeNever,
    SE_FILE_OBJECT, TreeResetNamedSecurityInfoW,
};
use windows::Win32::Security::{
    ACE_HEADER, ACL, ACL_REVISION, AccessCheck, AddAce, DACL_SECURITY_INFORMATION, DuplicateToken,
    GENERIC_MAPPING, GROUP_SECURITY_INFORMATION, GetAce, GetLengthSid, GetSecurityDescriptorControl,
    GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor, LookupAccountSidW,
    MapGenericMask, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SE_DACL_AUTO_INHERIT_REQ, SE_DACL_AUTO_INHERITED, SE_DACL_PROTECTED,
    SECURITY_DESCRIPTOR, SECURITY_DESCRIPTOR_CONTROL, SID_NAME_USE, SecurityIdentification,
    SetFileSecurityW, SetSecurityDescriptorControl, SetSecurityDescriptorDacl, SidTypeUser,
    TOKEN_DUPLICATE, TOKEN_QUERY, TOKEN_USER, TokenUser, UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ALL_ACCESS, FILE_APPEND_DATA, FILE_GENERIC_EXECUTE,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_WRITE_DATA,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

const WRITE_DAC: u32 = 0x0004_0000;
const DELETE: u32 = 0x0001_0000;
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
/// The kinds of entry that allow and that deny; the few others are left as they are.
const ALLOWED: u8 = 0;
const DENIED: u8 = 1;
/// An entry's flags: what is made inside the folder has it too, it is only for that, and it came
/// from the folder above.
const FOR_INSIDE: u8 = 0x01 | 0x02;
const ONLY_INSIDE: u8 = 0x08;
const INHERITED: u8 = 0x10;

const EVERYONE: &str = "S-1-1-0";
const GROUPS: [&str; 3] = ["S-1-5-32-545", "S-1-5-32-544", EVERYONE];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Privilege {
    Both,
    Read,
    Write,
    Nothing,
    Custom,
}

impl Privilege {
    /// What the person can choose, in the Mac's order.
    pub(super) const CHOICES: [Self; 4] = [Self::Both, Self::Read, Self::Write, Self::Nothing];

    fn of(mask: u32) -> Self {
        let (reads, writes) = (FILE_READ_DATA.0, FILE_WRITE_DATA.0 | FILE_APPEND_DATA.0);
        match (mask & reads == reads, mask & writes == writes, mask & (reads | writes) == 0) {
            (true, true, _) => Self::Both,
            (true, false, _) if mask & writes == 0 => Self::Read,
            (false, true, _) => Self::Write,
            (false, false, true) => Self::Nothing,
            _ => Self::Custom,
        }
    }

    fn mask(self) -> u32 {
        let read = FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0;
        match self {
            Self::Both => read | FILE_GENERIC_WRITE.0 | DELETE,
            Self::Read => read,
            Self::Write => FILE_GENERIC_WRITE.0 | FILE_GENERIC_EXECUTE.0 | FILE_READ_ATTRIBUTES.0,
            Self::Nothing | Self::Custom => 0,
        }
    }

    pub(super) fn label(self) -> &'static str {
        let t = finder_strings();
        match self {
            Self::Both => t.info_read_write,
            Self::Read => t.info_read_only,
            Self::Write => t.info_write_only,
            Self::Nothing => t.info_no_access,
            Self::Custom => t.info_custom,
        }
    }

    /// What it lets the person themself do, as a sentence.
    pub(super) fn mine(self) -> &'static str {
        let t = finder_strings();
        match self {
            Self::Both => t.info_you_can_both,
            Self::Read => t.info_you_can_read,
            Self::Write => t.info_you_can_write,
            Self::Nothing => t.info_you_can_nothing,
            Self::Custom => t.info_you_custom,
        }
    }
}

/// An account, as Windows numbers them. In whole words, which is how it wants them placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sid(Vec<u32>);

impl Sid {
    /// # Safety
    /// `raw` has to be a valid SID.
    unsafe fn copy(raw: PSID) -> Self {
        // SAFETY: Reads as many bytes as Windows says it has.
        let bytes = unsafe { std::slice::from_raw_parts(raw.0.cast::<u8>(), GetLengthSid(raw) as usize) };
        Self(words(bytes))
    }

    fn parse(text: &str) -> Option<Self> {
        let mut raw = PSID::default();
        // SAFETY: Windows makes the copy, freed once it is read.
        unsafe {
            ConvertStringSidToSidW(&HSTRING::from(text), &raw mut raw).ok()?;
            let sid = Self::copy(raw);
            LocalFree(Some(HLOCAL(raw.0)));
            Some(sid)
        }
    }

    fn raw(&self) -> PSID {
        PSID(self.0.as_ptr().cast_mut().cast())
    }

    fn text(&self) -> String {
        let mut text = PWSTR::null();
        // SAFETY: Windows makes the text, freed once it is read.
        unsafe {
            if ConvertSidToStringSidW(self.raw(), &raw mut text).is_err() {
                return String::new();
            }
            let read = text.to_string().unwrap_or_default();
            LocalFree(Some(HLOCAL(text.0.cast())));
            read
        }
    }

    /// The account's name, and whether it is a person's. May ask another computer.
    fn name(&self) -> Option<(String, bool)> {
        let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
        let (mut long, mut domain_long) = (256u32, 256u32);
        let mut kind = SID_NAME_USE::default();
        // SAFETY: Both texts are as long as told.
        unsafe {
            LookupAccountSidW(
                PCWSTR::null(),
                self.raw(),
                Some(PWSTR(name.as_mut_ptr())),
                &raw mut long,
                Some(PWSTR(domain.as_mut_ptr())),
                &raw mut domain_long,
                &raw mut kind,
            )
        }
        .ok()?;
        Some((String::from_utf16_lossy(&name[..long as usize]), kind == SidTypeUser))
    }
}

/// `bytes` in whole words, the last one filled with zeros.
fn words(bytes: &[u8]) -> Vec<u32> {
    let word = |four: &[u8]| {
        let mut all = [0u8; 4];
        all[..four.len()].copy_from_slice(four);
        u32::from_ne_bytes(all)
    };
    bytes.chunks(4).map(word).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Me,
    Person,
    Group,
    Everyone,
}

/// A row of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Rule {
    pub(super) who: Sid,
    pub(super) name: String,
    pub(super) kind: Kind,
    pub(super) privilege: Privilege,
}

impl Rule {
    pub(super) fn new(who: Sid, privilege: Privilege) -> Self {
        let (name, person) = who.name().unwrap_or_else(|| (who.text(), true));
        let kind = if Some(&who) == me().as_ref() {
            Kind::Me
        } else if who.text() == EVERYONE {
            Kind::Everyone
        } else if person {
            Kind::Person
        } else {
            Kind::Group
        };
        let name = if kind == Kind::Everyone { finder_strings().info_everyone.to_owned() } else { name };
        Self { who, name, kind, privilege }
    }
}

/// What is known of who may do what with a file, or with several of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Access {
    pub(super) rules: Vec<Rule>,
    /// What the person at this computer can do with it, by themself or by a group they are in.
    pub(super) mine: Privilege,
    /// Whether they can also change the list.
    pub(super) may_change: bool,
}

/// The person this process is of.
fn me() -> &'static Option<Sid> {
    static ME: OnceLock<Option<Sid>> = OnceLock::new();
    ME.get_or_init(|| {
        let token = Token::ours()?;
        let mut room = [0u64; 32];
        let mut read = 0;
        // SAFETY: `room` is as long as told, and what is read of it is what Windows put there.
        unsafe {
            let (into, size) = (room.as_mut_ptr().cast(), size_of_val(&room) as u32);
            GetTokenInformation(token.0, TokenUser, Some(into), size, &raw mut read).ok()?;
            Some(Sid::copy((*room.as_ptr().cast::<TOKEN_USER>()).User.Sid))
        }
    })
}

struct Token(HANDLE);

impl Token {
    fn ours() -> Option<Self> {
        let mut token = HANDLE::default();
        // SAFETY: Opens this process's own token to read it; closed when dropped.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &raw mut token) }.ok()?;
        Some(Self(token))
    }

    /// One of the kind that can be asked what it may do.
    fn to_ask(&self) -> Option<Self> {
        let mut token = HANDLE::default();
        // SAFETY: Makes a copy of a token that is open; closed when dropped.
        unsafe { DuplicateToken(self.0, SecurityIdentification, &raw mut token) }.ok()?;
        Some(Self(token))
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: Closes what this opened, once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// One entry of the list, whole.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    words: Vec<u32>,
    kind: u8,
    flags: u8,
}

impl Entry {
    /// Where the account starts: after the header and the rights.
    const WHO: usize = 2;

    fn new(who: &Sid, mask: u32, flags: u8) -> Self {
        let length = (Self::WHO + who.0.len()) * 4;
        let head = u32::from_ne_bytes([ALLOWED, flags, length as u8, (length >> 8) as u8]);
        let words = [head, mask].into_iter().chain(who.0.iter().copied()).collect();
        Self { words, kind: ALLOWED, flags }
    }

    /// Whom it is about and what it says of them, when it is of a kind that says so plainly.
    fn told(&self) -> Option<(Sid, u32)> {
        if !matches!(self.kind, ALLOWED | DENIED) || self.words.len() <= Self::WHO {
            return None;
        }
        let mut mask = self.words[1];
        let map = GENERIC_MAPPING {
            GenericRead: FILE_GENERIC_READ.0,
            GenericWrite: FILE_GENERIC_WRITE.0,
            GenericExecute: FILE_GENERIC_EXECUTE.0,
            GenericAll: FILE_ALL_ACCESS.0,
        };
        // SAFETY: Changes a number of ours.
        unsafe { MapGenericMask(&raw mut mask, &raw const map) };
        Some((Sid(self.words[Self::WHO..].to_vec()), mask))
    }

    fn is_of(&self, who: &Sid) -> bool {
        self.told().is_some_and(|(sid, _)| sid == *who)
    }

    fn set_flags(&mut self, flags: u8) {
        self.flags = flags;
        let mut head = self.words[0].to_ne_bytes();
        head[1] = flags;
        self.words[0] = u32::from_ne_bytes(head);
    }
}

/// A file's list as it is kept, to change it or to put it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Kept {
    /// `None` when there is no list, which lets everyone do everything.
    entries: Option<Vec<Entry>>,
    /// It takes nothing from the folder it is in.
    apart: bool,
}

/// What Windows gave of a file; freed when dropped.
struct Told {
    descriptor: PSECURITY_DESCRIPTOR,
    list: *mut ACL,
}

impl Told {
    fn of(path: &Path) -> Option<Self> {
        let (mut descriptor, mut list) = (PSECURITY_DESCRIPTOR::default(), std::ptr::null_mut());
        let what = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        let path = HSTRING::from(path.as_os_str());
        // SAFETY: Windows makes the descriptor `list` points into.
        let done = unsafe {
            GetNamedSecurityInfoW(
                &path,
                SE_FILE_OBJECT,
                what,
                None,
                None,
                Some(&raw mut list),
                None,
                &raw mut descriptor,
            )
        };
        (done == ERROR_SUCCESS).then_some(Self { descriptor, list })
    }

    fn entries(&self) -> Option<Vec<Entry>> {
        if self.list.is_null() {
            return None;
        }
        // SAFETY: The list is valid while the descriptor is, and each entry is as long as it says.
        unsafe {
            let each = (0..u32::from((*self.list).AceCount)).filter_map(|n| {
                let mut entry = std::ptr::null_mut();
                GetAce(self.list, n, &raw mut entry).ok()?;
                let head = *entry.cast::<ACE_HEADER>();
                let bytes = std::slice::from_raw_parts(entry.cast::<u8>(), usize::from(head.AceSize));
                Some(Entry { words: words(bytes), kind: head.AceType, flags: head.AceFlags })
            });
            Some(each.collect())
        }
    }

    /// The rights this process has.
    fn ours(&self) -> u32 {
        let Some(token) = Token::ours().and_then(|token| token.to_ask()) else { return 0 };
        let map = GENERIC_MAPPING {
            GenericRead: FILE_GENERIC_READ.0,
            GenericWrite: FILE_GENERIC_WRITE.0,
            GenericExecute: FILE_GENERIC_EXECUTE.0,
            GenericAll: FILE_ALL_ACCESS.0,
        };
        let mut used = PRIVILEGE_SET::default();
        let mut long = size_of::<PRIVILEGE_SET>() as u32;
        let (mut rights, mut granted) = (0u32, BOOL::default());
        // SAFETY: Only asks, with a descriptor that has all the parts the question needs.
        let asked = unsafe {
            AccessCheck(
                self.descriptor,
                token.0,
                MAXIMUM_ALLOWED,
                &raw const map,
                Some(&raw mut used),
                &raw mut long,
                &raw mut rights,
                &raw mut granted,
            )
        };
        if asked.is_ok() && granted.as_bool() { rights } else { 0 }
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        // SAFETY: Frees what `GetNamedSecurityInfoW` made, once.
        unsafe { LocalFree(Some(HLOCAL(self.descriptor.0))) };
    }
}

impl Kept {
    pub(super) fn of(path: &Path) -> Option<Self> {
        let told = Told::of(path)?;
        let (mut control, mut revision) = (0u16, 0u32);
        // SAFETY: Reads two numbers of a descriptor that is valid.
        unsafe { GetSecurityDescriptorControl(told.descriptor, &raw mut control, &raw mut revision) }.ok()?;
        Some(Self { entries: told.entries(), apart: control & SE_DACL_PROTECTED.0 != 0 })
    }

    /// Gives `who` the privilege `to`, or takes them out of the list.
    fn give(&mut self, who: &Sid, to: Option<Privilege>, folder: bool) {
        let all = || vec![Entry::new(&everyone(), FILE_ALL_ACCESS.0, if folder { FOR_INSIDE } else { 0 })];
        let entries = self.entries.get_or_insert_with(all);
        // What came from the folder above cannot be changed here: the file keeps a copy of its
        // own, and takes nothing from there any more.
        if entries.iter().any(|entry| entry.flags & INHERITED != 0 && entry.is_of(who)) {
            self.apart = true;
            entries.iter_mut().for_each(|entry| entry.set_flags(entry.flags & !INHERITED));
        }
        entries.retain(|entry| !entry.is_of(who));
        let mask = to.map_or(0, Privilege::mask);
        if mask != 0 {
            // After the file's own, before those from the folder above.
            let own = entries.iter().take_while(|entry| entry.flags & INHERITED == 0).count();
            entries.insert(own, Entry::new(who, mask, if folder { FOR_INSIDE } else { 0 }));
        }
    }

    /// Whether the file has this list now. What is in a folder keeps its own.
    pub(super) fn put(&self, path: &Path) -> bool {
        let Some(list) = self.list() else { return false };
        let mut descriptor = SECURITY_DESCRIPTOR::default();
        let raw = PSECURITY_DESCRIPTOR((&raw mut descriptor).cast());
        let flags = SE_DACL_AUTO_INHERIT_REQ | SE_DACL_AUTO_INHERITED | SE_DACL_PROTECTED;
        let on = SE_DACL_AUTO_INHERIT_REQ
            | SE_DACL_AUTO_INHERITED
            | if self.apart { SE_DACL_PROTECTED } else { SECURITY_DESCRIPTOR_CONTROL(0) };
        let list = self.entries.is_some().then_some(list.as_ptr().cast::<ACL>());
        // By its name: a file that is open would have to be one its owner may still open.
        // SAFETY: The descriptor and the list it points to outlive the calls.
        unsafe {
            InitializeSecurityDescriptor(raw, 1)
                .and_then(|()| SetSecurityDescriptorDacl(raw, true, list, false))
                .and_then(|()| SetSecurityDescriptorControl(raw, flags, on))
                .and_then(|()| SetFileSecurityW(&HSTRING::from(path), DACL_SECURITY_INFORMATION, raw).ok())
        }
        .is_ok()
    }

    /// The entries as Windows takes them.
    fn list(&self) -> Option<Vec<u32>> {
        let entries = self.entries.as_deref().unwrap_or_default();
        let length = size_of::<ACL>() / 4 + entries.iter().map(|entry| entry.words.len()).sum::<usize>();
        let mut list = vec![0u32; length];
        let start = list.as_mut_ptr().cast::<ACL>();
        // SAFETY: There is room for the list's head and all of the entries.
        unsafe {
            InitializeAcl(start, length as u32 * 4, ACL_REVISION).ok()?;
            for entry in entries {
                let long = entry.words.len() as u32 * 4;
                AddAce(start, ACL_REVISION, u32::MAX, entry.words.as_ptr().cast(), long).ok()?;
            }
        }
        Some(list)
    }
}

fn everyone() -> Sid {
    Sid::parse(EVERYONE).expect("everyone is an account Windows always knows")
}

/// Who may do what with `path`. May take a while: Windows may ask another computer for a name.
pub(super) fn read(path: &Path) -> Option<Access> {
    let told = Told::of(path)?;
    let rights = told.ours();
    let mut rules: Vec<(Sid, u32, u32)> = Vec::new();
    match told.entries() {
        None => rules.push((everyone(), FILE_ALL_ACCESS.0, 0)),
        Some(entries) => {
            for entry in entries.iter().filter(|entry| entry.flags & ONLY_INSIDE == 0) {
                let Some((who, mask)) = entry.told() else { continue };
                let at = rules.iter().position(|(one, ..)| *one == who).unwrap_or_else(|| {
                    rules.push((who, 0, 0));
                    rules.len() - 1
                });
                let (_, allowed, denied) = &mut rules[at];
                if entry.kind == ALLOWED { *allowed |= mask } else { *denied |= mask }
            }
        }
    }
    let rule = |(who, allowed, denied): (Sid, u32, u32)| Rule::new(who, Privilege::of(allowed & !denied));
    let mut rules: Vec<Rule> = rules.into_iter().map(rule).collect();
    rules.sort_by_key(|rule| rule.kind);
    Some(Access { rules, mine: Privilege::of(rights), may_change: rights & WRITE_DAC != 0 })
}

/// The same of several: who is in the list of all of them, with what differs told as custom.
pub(super) fn read_all(paths: &[PathBuf]) -> Option<Access> {
    let (first, others) = paths.split_first()?;
    let mut all = read(first)?;
    for path in others {
        let one = read(path)?;
        all.rules.retain_mut(|rule| {
            let same = one.rules.iter().find(|other| other.who == rule.who);
            if same.is_some_and(|other| other.privilege != rule.privilege) {
                rule.privilege = Privilege::Custom;
            }
            same.is_some()
        });
        if one.mine != all.mine {
            all.mine = Privilege::Custom;
        }
        all.may_change &= one.may_change;
    }
    Some(all)
}

/// Whether each of `paths` now gives `who` the privilege `to`, or nothing at all to them.
pub(super) fn change(paths: &[PathBuf], who: &Sid, to: Option<Privilege>) -> bool {
    let mut all = true;
    for path in paths {
        all &= Kept::of(path).is_some_and(|mut kept| {
            kept.give(who, to, path.is_dir());
            kept.put(path)
        });
    }
    all
}

/// Has all that is in `folder`, however deep, take its permissions and nothing else's.
pub(super) fn apply_inside(folder: &Path) -> bool {
    let (Some(kept), Some(told)) = (Kept::of(folder), Told::of(folder)) else { return false };
    let how = if kept.apart { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
    // SAFETY: The list is valid while `told` is.
    let done = unsafe {
        TreeResetNamedSecurityInfoW(
            &HSTRING::from(folder.as_os_str()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | how,
            None,
            None,
            Some(told.list),
            None,
            false,
            None,
            ProgressInvokeNever,
            None,
        )
    };
    done == ERROR_SUCCESS
}

/// The people with a place of their own on this computer and the groups all of them are in, to add
/// one to the list.
pub(super) fn people() -> Vec<Rule> {
    let accounts = profiles().into_iter().filter(|text| text.starts_with("S-1-5-21-"));
    let all = accounts.chain(GROUPS.map(str::to_owned)).filter_map(|text| Sid::parse(&text));
    let mut people: Vec<Rule> =
        all.filter(|who| who.name().is_some()).map(|who| Rule::new(who, Privilege::Read)).collect();
    people.sort_by_key(|rule| rule.kind);
    people
}

fn profiles() -> Vec<String> {
    struct Open(HKEY);
    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: Closes what this opened, once.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }
    let mut raw = HKEY::default();
    let place = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList");
    let mut names = Vec::new();
    // SAFETY: Opens a key to read it, closed when dropped.
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, place, None, KEY_ENUMERATE_SUB_KEYS, &raw mut raw) }.is_err() {
        return names;
    }
    let key = Open(raw);
    let mut name = [0u16; 256];
    for n in 0.. {
        let mut long = name.len() as u32;
        let into = Some(PWSTR(name.as_mut_ptr()));
        // SAFETY: Writes at most `long` characters, and how many they were.
        if unsafe { RegEnumKeyExW(key.0, n, into, &raw mut long, None, None, None, None) }.is_err() {
            break;
        }
        names.push(String::from_utf16_lossy(&name[..long as usize]));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("mako-permissions-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A list with this one person, for the tests not to go by what the folder they run in gives.
    fn alone(path: &Path, to: Privilege) {
        let mut kept = Kept { entries: Some(Vec::new()), apart: true };
        kept.give(me().as_ref().unwrap(), Some(to), path.is_dir());
        assert!(kept.put(path));
    }

    #[test]
    fn rights_are_told_as_the_privileges_of_the_mac() {
        for privilege in Privilege::CHOICES {
            assert_eq!(Privilege::of(privilege.mask()), privilege);
        }
        assert_eq!(Privilege::of(FILE_ALL_ACCESS.0), Privilege::Both);
        assert_eq!(Privilege::of(FILE_GENERIC_READ.0 | FILE_APPEND_DATA.0), Privilege::Custom);
        assert_eq!(Privilege::of(0), Privilege::Nothing);
    }

    #[test]
    fn a_privilege_is_changed_and_put_back() {
        let folder = folder("change");
        let file = folder.join("notes.txt");
        std::fs::write(&file, "x").unwrap();
        let before = Kept::of(&file).unwrap();
        let me = me().clone().unwrap();
        alone(&file, Privilege::Both);
        let access = read(&file).unwrap();
        assert_eq!((access.mine, access.may_change), (Privilege::Both, true));
        assert_eq!((access.rules.len(), access.rules[0].kind), (1, Kind::Me));

        assert!(change(std::slice::from_ref(&file), &me, Some(Privilege::Read)));
        assert_eq!(read(&file).unwrap().mine, Privilege::Read);
        assert!(std::fs::write(&file, "y").is_err(), "it can only be read");

        // Whoever owns a file can always give it back to themself.
        assert!(change(std::slice::from_ref(&file), &me, Some(Privilege::Nothing)));
        let access = read(&file).unwrap();
        assert_eq!((access.mine, access.may_change), (Privilege::Nothing, true));
        assert!(access.rules.is_empty());

        assert!(before.put(&file));
        assert_eq!(Kept::of(&file).unwrap(), before);
        std::fs::write(&file, "z").unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_came_from_the_folder_above_is_copied_once_it_changes() {
        let folder = folder("above");
        alone(&folder, Privilege::Both);
        let file = folder.join("notes.txt");
        std::fs::write(&file, "x").unwrap();
        let kept = Kept::of(&file).unwrap();
        assert!(!kept.apart && kept.entries.as_ref().unwrap().iter().all(|entry| entry.flags & INHERITED != 0));

        // Someone new goes first, and the rest stays as it came.
        let paths = [file.clone()];
        assert!(change(&paths, &everyone(), Some(Privilege::Read)));
        let with = Kept::of(&file).unwrap();
        assert!(!with.apart);
        assert_eq!(with.entries.as_ref().unwrap().len(), kept.entries.as_ref().unwrap().len() + 1);
        assert_eq!(read(&file).unwrap().rules.last().unwrap().kind, Kind::Everyone);

        assert!(change(&paths, me().as_ref().unwrap(), Some(Privilege::Read)));
        assert!(Kept::of(&file).unwrap().apart);
        assert_eq!(read(&file).unwrap().rules[0].privilege, Privilege::Read);

        // And taken from the folder again, with all that is in it.
        assert!(apply_inside(&folder));
        let again = read(&file).unwrap();
        assert_eq!((again.rules.len(), again.rules[0].privilege), (1, Privilege::Both));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_folder_changes_alone() {
        let folder = folder("alone");
        alone(&folder, Privilege::Both);
        let inside = folder.join("notes.txt");
        std::fs::write(&inside, "x").unwrap();
        assert!(change(std::slice::from_ref(&folder), &everyone(), Some(Privilege::Read)));
        assert_eq!(read(&folder).unwrap().rules.len(), 2);
        assert_eq!(read(&inside).unwrap().rules.len(), 1, "what was in it stays as it was");
        let both = read_all(&[folder.clone(), inside]).unwrap();
        assert_eq!((both.rules.len(), both.mine), (1, Privilege::Both));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn there_is_someone_to_add() {
        let people = people();
        assert!(people.iter().any(|rule| rule.kind == Kind::Me));
        assert_eq!(people.last().unwrap().kind, Kind::Everyone);
        assert!(people.iter().all(|rule| !rule.name.is_empty()));
    }

    #[test]
    fn a_file_that_is_not_there_has_no_list() {
        assert!(read(Path::new(r"C:\no such folder\nothing.txt")).is_none());
        assert!(!change(&[PathBuf::from(r"C:\no such folder\nothing.txt")], &everyone(), None));
    }
}
