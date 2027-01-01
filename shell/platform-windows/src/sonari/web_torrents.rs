//! The torrents that come, next to the other files Sonari brings itself ([`super::files`]), and the
//! program that brings them: `mako-sonari.exe` once more, by itself, started for the first torrent and
//! gone with the last. What it is told and what it says is in `shell_core::sonari::torrents`; what it
//! does is the `sonari-torrents` crate's.
//!
//! A private window's come by a program of their own, which writes nothing down.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::path::Path;
use std::sync::{Condvar, MutexGuard, PoisonError};

use shell_core::sonari::torrents::{Found, MOST_BYTES, Now, Order, Refused, Rules, Said, Source, is_torrent};

use super::super::in_parts::Post;
use super::files::{Own, Work};
use super::*;

/// What starts the program as the engine of torrents, and what keeps it to this PC, for a trial.
pub const TORRENTS_FLAG: &str = "--torrents";
const NEAR: &str = "MAKO_SONARI_TORRENTS_NEAR";
/// How long it stays with every torrent at rest.
const IDLE: Duration = Duration::from_secs(20);
/// The most memory it may take: past it, it breaks and not the PC.
const MOST_MEMORY: usize = 1 << 30;

/// The two programs, each there only while it has something to do.
#[derive(Default)]
pub(super) struct Engines {
    usual: Option<Arc<Talk>>,
    private: Option<Arc<Talk>>,
    rules: Rules,
    runs: u64,
}

/// What one of them is told, by the thread that speaks to it.
struct Talk {
    run: u64,
    told: Mutex<Told>,
    changed: Condvar,
}

#[derive(Default)]
struct Told {
    orders: VecDeque<Order>,
    /// Nothing it has is moving: it goes, unless told something before long.
    idle: bool,
    /// It goes now.
    leaves: bool,
    /// It hears nothing any more: another takes its place.
    over: bool,
    /// Its process ended.
    gone: bool,
}

impl Talk {
    fn lock(&self) -> MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False when it goes already and hears nothing more.
    fn tell(&self, order: Order) -> bool {
        let mut told = self.lock();
        if told.over || told.gone {
            return false;
        }
        told.orders.push_back(order);
        self.changed.notify_all();
        true
    }

    fn rest(&self, idle: bool) {
        let mut told = self.lock();
        if told.idle != idle {
            told.idle = idle;
            self.changed.notify_all();
        }
    }

    fn leave(&self) {
        self.lock().leaves = true;
        self.changed.notify_all();
    }

    /// Its process ended. Whether nobody had asked it to.
    fn ended(&self) -> bool {
        let mut told = self.lock();
        let alone = !told.over && !told.leaves;
        told.gone = true;
        self.changed.notify_all();
        alone
    }

    fn wait_gone(&self, until: Instant) {
        let left = until.saturating_duration_since(Instant::now());
        let _ = self.changed.wait_timeout_while(self.lock(), left, |told| !told.gone);
    }

    /// What it is to be told next: nothing once it is to go.
    fn next(&self) -> Option<Order> {
        let mut told = self.lock();
        let mut since = Instant::now();
        loop {
            if told.gone {
                told.over = true;
                return None;
            }
            if let Some(order) = told.orders.pop_front() {
                return Some(order);
            }
            let left = IDLE.saturating_sub(since.elapsed());
            if told.leaves || told.idle && left.is_zero() {
                told.over = true;
                return None;
            }
            if told.idle {
                told = self.changed.wait_timeout(told, left).unwrap_or_else(PoisonError::into_inner).0;
            } else {
                told = self.changed.wait(told).unwrap_or_else(PoisonError::into_inner);
                since = Instant::now();
            }
        }
    }
}

// ----- What they say -----

/// What a program says, for the windows' own thread.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Word {
    Said(Said),
    /// That run of it ended with nobody asking it to.
    Broke(u64),
}

/// What a word is about: something looked at, or a torrent.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum About {
    Look(u64),
    Hash(bool, String),
}

/// What the programs said and no window took yet, and which window each word is for.
#[derive(Default)]
pub(super) struct Mail {
    words: Mutex<Vec<(bool, Word)>>,
    homes: Mutex<HashMap<About, AppWakeHandle>>,
}

impl Word {
    fn about(&self, private: bool) -> Option<About> {
        match self {
            Self::Said(Said::Found { look, .. } | Said::NotFound { look, .. } | Said::Slow { look }) => Some(About::Look(*look)),
            Self::Said(Said::Is { hash, .. } | Said::Paused { hash } | Said::Whole { hash, .. } | Said::Stopped { hash, .. } | Said::Refused { hash, .. }) => {
                Some(About::Hash(private, hash.clone()))
            }
            Self::Broke(_) => None,
        }
    }
}

impl Mail {
    fn homes(&self) -> MutexGuard<'_, HashMap<About, AppWakeHandle>> {
        self.homes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The window that hears of `word`: the one it is for or, with that one closed, another like it.
    fn hearer(&self, private: bool, word: &Word, post: &Post) -> Option<AppWakeHandle> {
        let homes = self.homes();
        let like = |about: &&About| matches!(about, About::Hash(is, _) if *is == private);
        let home = match word.about(private) {
            Some(about) => homes.get(&about).copied(),
            None => homes.keys().find(like).or_else(|| homes.keys().next()).and_then(|about| homes.get(about)).copied(),
        };
        home.and_then(|home| post.hearer(home, private))
    }

    /// Of how a torrent goes only the last word is of use.
    fn put(&self, private: bool, word: Word, post: &Post) {
        let hearer = self.hearer(private, &word, post);
        let mut words = self.words.lock().unwrap_or_else(PoisonError::into_inner);
        let same = |(is, before): &(bool, Word)| match (before, &word) {
            (Word::Said(Said::Is { hash: a, .. }), Word::Said(Said::Is { hash: b, .. })) => *is == private && a == b,
            _ => false,
        };
        words.retain(|before| !same(before));
        words.push((private, word));
        drop(words);
        if let Some(window) = hearer {
            window.wake();
        }
    }

    /// Takes the words for the window of `wake`, and those nobody else is there to hear.
    fn take(&self, wake: AppWakeHandle, post: &Post) -> Vec<(bool, Word)> {
        let mut words = self.words.lock().unwrap_or_else(PoisonError::into_inner);
        if words.is_empty() {
            return Vec::new();
        }
        let ours = |(private, word): &(bool, Word)| self.hearer(*private, word, post).is_none_or(|window| window.hwnd() == wake.hwnd());
        let (taken, left) = std::mem::take(&mut *words).into_iter().partition(ours);
        *words = left;
        taken
    }
}

/// A job whose programs end with this one, whatever happens to it.
struct Job(windows::Win32::Foundation::HANDLE);

// SAFETY: A job's handle may be used and closed on any thread.
unsafe impl Send for Job {}

impl Job {
    fn with(child: &Child) -> Option<Self> {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::*;
        // SAFETY: Makes a job with no name, sets its limits from a struct of its own size, and puts in it
        // the program just started.
        unsafe {
            let job = Self(CreateJobObjectW(None, None).ok()?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            limits.ProcessMemoryLimit = MOST_MEMORY;
            SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32).ok()?;
            AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())).ok()?;
            Some(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: Opened by this file and closed once.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

fn start() -> std::io::Result<Child> {
    /// `CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS`: what the person looks at goes first.
    const QUIET: u32 = 0x0800_0000 | 0x4000;
    let mut command = Command::new(std::env::current_exe()?);
    command.arg(TORRENTS_FLAG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(QUIET).spawn()
}

/// Runs the program and speaks to it, on a thread of its own, until it is to go.
fn speak(talk: &Talk, says: impl Fn(Word) + Send + Sync) {
    let ended = || {
        if talk.ended() {
            says(Word::Broke(talk.run));
        }
    };
    let Ok(mut child) = start() else {
        return ended();
    };
    let _job = Job::with(&child);
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return ended();
    };
    std::thread::scope(|scope| {
        let hears = std::thread::Builder::new().name("sonari-torrents-says".into()).spawn_scoped(scope, || {
            for said in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(said) = serde_json::from_str(&said) {
                    says(Word::Said(said));
                }
            }
            ended();
        });
        if hears.is_ok() {
            while let Some(order) = talk.next() {
                let Ok(text) = serde_json::to_string(&order) else {
                    continue;
                };
                if writeln!(input, "{text}").and_then(|()| input.flush()).is_err() {
                    break;
                }
            }
        }
        // The end of what it is told is what has it go.
        drop(input);
    });
    let _ = child.wait();
    ended();
}

impl Engines {
    fn slot(&mut self, private: bool) -> &mut Option<Arc<Talk>> {
        if private { &mut self.private } else { &mut self.usual }
    }

    /// Tells the program of the torrents of the windows that are `private`, or of the others,
    /// starting it if it is not there.
    fn tell(&mut self, private: bool, order: Order, mail: &Arc<Mail>, post: &Arc<Post>) {
        if self.slot(private).as_ref().is_some_and(|talk| talk.tell(order.clone())) {
            return;
        }
        let notes = (!private).then(|| notes_folder().to_string_lossy().into_owned());
        let near = std::env::var_os(NEAR).is_some();
        let orders = VecDeque::from([Order::Begin { notes, near }, Order::Rules(self.rules), order]);
        self.runs += 1;
        let talk = Arc::new(Talk { run: self.runs, told: Mutex::new(Told { orders, ..Told::default() }), changed: Condvar::new() });
        let (own, mail, post) = (talk.clone(), mail.clone(), post.clone());
        let started = std::thread::Builder::new().name("sonari-torrents".into()).spawn(move || speak(&own, |word| mail.put(private, word, &post)));
        if started.is_ok() {
            *self.slot(private) = Some(talk);
        }
    }
}

/// Where what is known of the torrents is written.
fn notes_folder() -> PathBuf {
    super::super::data_dir().join("sonari-torrents")
}

/// How much there is of the one of `hash` that did not come to its end, if anything is known of it.
pub(in super::super) fn torrent_left(hash: &str) -> Option<u64> {
    let plain = hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    let text = std::fs::read(notes_folder().join(format!("{hash}.json"))).ok().filter(|_| plain)?;
    serde_json::from_slice::<serde_json::Value>(&text).ok()?.get("received")?.as_u64()
}

/// A torrent that comes, as the files Sonari brings are known ([`Work`]).
#[derive(Clone)]
pub(super) struct Coming {
    engines: Rc<RefCell<Engines>>,
    mail: Arc<Mail>,
    post: Arc<Post>,
    hash: String,
    path: String,
    private: bool,
    wanted: Rc<Cell<bool>>,
}

impl Coming {
    fn tell(&self, order: Order) {
        self.engines.borrow_mut().tell(self.private, order, &self.mail, &self.post);
    }

    pub(super) fn path(&self) -> String {
        self.path.clone()
    }

    pub(super) fn is_wanted(&self) -> bool {
        self.wanted.get()
    }

    pub(super) fn pause(&self) {
        self.wanted.set(false);
        self.tell(Order::Pause { hash: self.hash.clone() });
    }

    pub(super) fn resume(&self) {
        self.wanted.set(true);
        self.tell(Order::GoOn { hash: self.hash.clone() });
    }

    pub(super) fn cancel(&self) {
        self.tell(Order::Drop { hash: self.hash.clone() });
    }
}

/// What the sheet about torrent `look`, or its line of the list, hears.
#[derive(Clone, Debug, PartialEq)]
pub(in super::super) enum TorrentNews {
    Found { look: u64, found: Box<Found> },
    NotFound { look: u64, why: Refused },
    Slow { look: u64 },
    /// How the one at line `key` is.
    Is { key: u64, now: Now },
    /// It is whole; `on` while others go on getting it from here.
    Shared { key: u64, on: bool },
    /// A torrent's own file came from page `page`, to be read; with no `path`, it did not.
    File { page: u64, path: Option<String> },
}

impl Common {
    /// The line of torrent `hash`.
    fn torrent_key(&self, hash: &str, private: bool) -> Option<u64> {
        let own = self.own.borrow();
        own.iter().find(|(_, own)| own.private == private && own.work.torrent().is_some_and(|torrent| torrent.hash == hash)).map(|(key, _)| *key)
    }

    /// Whether nothing of a program's moves: it may go. A torrent of a private window that rests is
    /// nowhere but in it.
    fn torrents_rest(&self, private: bool) {
        let looks = self.looks.borrow().values().any(|asks| asks.private == private);
        let own = self.own.borrow();
        let moves = looks || own.values().filter(|own| own.private == private).filter_map(|own| own.work.torrent()).any(|torrent| private || torrent.is_wanted());
        if let Some(talk) = self.torrents.borrow_mut().slot(private).as_ref() {
            talk.rest(!moves);
        }
    }

    /// The program of the torrents goes, having written down how far each is.
    pub(super) fn torrents_leave(&self, private: bool, until: Instant) {
        let talk = self.torrents.borrow_mut().slot(private).take();
        if let Some(talk) = talk {
            talk.leave();
            talk.wait_gone(until);
        }
    }

    fn tell_torrents(&self, private: bool, order: Order) {
        self.torrents.borrow_mut().tell(private, order, &self.mail, &self.post);
        self.torrents_rest(private);
    }

    fn stop_looking(&self, look: u64) {
        let asks = self.looks.borrow_mut().remove(&look);
        self.mail.homes().remove(&About::Look(look));
        if let Some(asks) = asks {
            if let Some(file) = asks.file {
                let _ = std::fs::remove_file(file);
            }
            self.tell_torrents(asks.private, Order::LookNoMore { look });
        }
    }

    /// Torrent `key` is brought no more: its words are for nobody.
    pub(super) fn torrent_over(&self, own: &Own) {
        if let Some(torrent) = own.work.torrent() {
            self.mail.homes().remove(&About::Hash(own.private, torrent.hash.clone()));
            self.torrents_rest(own.private);
        }
    }
}

/// Who asked what is in a torrent.
pub(super) struct Asks {
    private: bool,
    /// Brought from a site only to be read: it goes then.
    file: Option<String>,
}

/// Something asked about a torrent. Once let go, nobody wants the answer.
pub(in super::super) struct Look {
    number: u64,
    common: Common,
}

impl Look {
    pub(in super::super) fn is(&self, number: u64) -> bool {
        self.number == number
    }

    /// The sheet that asks went to the window of `wake`.
    pub(in super::super) fn moves_to(&self, wake: AppWakeHandle) {
        self.common.mail.homes().insert(About::Look(self.number), wake);
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        self.common.stop_looking(self.number);
    }
}

impl PartialEq for Look {
    fn eq(&self, other: &Self) -> bool {
        self.number == other.number
    }
}

impl std::fmt::Debug for Look {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple(stringify!(Look)).field(&self.number).finish()
    }
}

impl Web {
    /// Asks what is in a torrent; `passing` when it is a file only brought to be read.
    pub(in super::super) fn look_at_torrent(&self, source: Source, passing: bool) -> Look {
        let common = self.common.clone();
        let number = common.next_key();
        let file = match &source {
            Source::File(path) if passing => Some(path.clone()),
            _ => None,
        };
        common.looks.borrow_mut().insert(number, Asks { private: self.private, file });
        common.mail.homes().insert(About::Look(number), self.wake);
        common.tell_torrents(self.private, Order::Look { look: number, source });
        Look { number, common }
    }

    /// Has a torrent come to `folder`, named `name`: the key its line of the list goes by.
    pub(in super::super) fn bring_torrent(&self, hash: &str, source: Source, folder: &str, name: &str, chosen: Option<Vec<usize>>) -> u64 {
        let key = self.keep_torrent(hash, Path::new(folder).join(name).to_string_lossy().into_owned());
        self.common.tell_torrents(self.private, Order::Bring { hash: hash.to_string(), source, folder: folder.to_string(), name: name.to_string(), chosen });
        key
    }

    /// Goes on with one of another day, which goes to `path`.
    pub(in super::super) fn torrent_goes_on(&self, hash: &str, path: &str) -> u64 {
        let key = self.keep_torrent(hash, path.to_string());
        self.common.tell_torrents(self.private, Order::GoOn { hash: hash.to_string() });
        key
    }

    fn keep_torrent(&self, hash: &str, path: String) -> u64 {
        let common = &self.common;
        let key = common.next_key();
        let coming = Coming {
            engines: common.torrents.clone(),
            mail: common.mail.clone(),
            post: common.post.clone(),
            hash: hash.to_string(),
            path,
            private: self.private,
            wanted: Rc::new(Cell::new(true)),
        };
        common.mail.homes().insert(About::Hash(self.private, hash.to_string()), self.wake);
        common.own.borrow_mut().insert(key, Own { work: Work::Torrent(coming), home: self.wake, private: self.private });
        key
    }

    /// What came of torrent `hash`, which nobody brings now, goes.
    pub(in super::super) fn discard_torrent(&self, hash: &str) {
        self.common.tell_torrents(self.private, Order::Drop { hash: hash.to_string() });
    }

    /// How fast torrents go, and whether they are shared, from now on.
    pub(in super::super) fn rule_torrents(&self, rules: Rules) {
        let mut engines = self.common.torrents.borrow_mut();
        if std::mem::replace(&mut engines.rules, rules) == rules {
            return;
        }
        // One that is not there is told as it starts.
        for talk in [&engines.usual, &engines.private].into_iter().flatten() {
            talk.tell(Order::Rules(rules));
        }
    }

    /// What the programs of the torrents say to this window.
    pub(super) fn take_torrent_news(&self, out: &mut Vec<Note>) {
        for (private, word) in self.common.mail.take(self.wake, &self.common.post) {
            match word {
                Word::Said(said) => self.common.torrent_said(private, said, out),
                Word::Broke(run) => self.common.torrents_broke(private, run, out),
            }
        }
    }
}

impl Common {
    fn torrent_said(&self, private: bool, said: Said, out: &mut Vec<Note>) {
        // It was read: a file that was only brought for that goes. False when nobody waits for it.
        let read = |look: u64| {
            let mut looks = self.looks.borrow_mut();
            let file = looks.get_mut(&look).map(|asks| asks.file.take());
            if let Some(Some(file)) = &file {
                let _ = std::fs::remove_file(file);
            }
            file.is_some()
        };
        match said {
            Said::Found { look, found } => {
                if read(look) {
                    out.push(Note::Torrent(TorrentNews::Found { look, found: Box::new(found) }));
                }
            }
            Said::NotFound { look, why } => {
                if read(look) {
                    self.looks.borrow_mut().remove(&look);
                    out.push(Note::Torrent(TorrentNews::NotFound { look, why }));
                }
            }
            Said::Slow { look } => out.push(Note::Torrent(TorrentNews::Slow { look })),
            Said::Is { ref hash, .. } | Said::Paused { ref hash } | Said::Whole { ref hash, .. } | Said::Stopped { ref hash, .. } | Said::Refused { ref hash, .. } => {
                // Canceled, it has nothing to say.
                if let Some(key) = self.torrent_key(hash, private) {
                    self.torrent_went(key, said, out);
                }
            }
        }
        self.torrents_rest(private);
    }

    /// What was said of the torrent of line `key`.
    fn torrent_went(&self, key: u64, said: Said, out: &mut Vec<Note>) {
        let work = self.own.borrow().get(&key).map(|own| (own.work.is_wanted(), own.work.path()));
        let (wanted, path) = work.unwrap_or_default();
        // What it had is written down: it goes on from there another time.
        let stopped = |why| DownloadEnd::Interrupted { why, live: false };
        let state = match said {
            Said::Is { now, .. } => return out.push(Note::Torrent(TorrentNews::Is { key, now })),
            Said::Paused { .. } if wanted => return,
            Said::Paused { .. } => DownloadEnd::Paused,
            Said::Whole { path: at, shared, .. } => {
                if at != path {
                    out.push(Note::DownloadMoved { key, path: at });
                }
                out.push(Note::Torrent(TorrentNews::Shared { key, on: shared }));
                DownloadEnd::Completed
            }
            Said::Stopped { why, .. } => stopped(why),
            Said::Refused { why, .. } => stopped(if why == Refused::Engine { Stopped::Unknown } else { Stopped::Refused }),
            Said::Found { .. } | Said::NotFound { .. } | Said::Slow { .. } => return,
        };
        out.push(Note::DownloadState { key, state });
    }

    /// Run `run` of the program ended by itself, with all it had: each can go on from what was
    /// written down.
    fn torrents_broke(&self, private: bool, run: u64, out: &mut Vec<Note>) {
        // One started since then has some of them: all begin anew together.
        if let Some(other) = self.torrents.borrow_mut().slot(private).take().filter(|talk| talk.run != run) {
            other.leave();
        }
        let looks: Vec<u64> = self.looks.borrow().iter().filter(|(_, asks)| asks.private == private).map(|(look, _)| *look).collect();
        for look in looks {
            self.looks.borrow_mut().remove(&look);
            out.push(Note::Torrent(TorrentNews::NotFound { look, why: Refused::Engine }));
        }
        let own = self.own.borrow();
        let lost = own.iter().filter(|(_, own)| own.private == private && own.work.torrent().is_some());
        out.extend(lost.map(|(key, _)| Note::DownloadState { key: *key, state: DownloadEnd::Interrupted { why: Stopped::Unknown, live: false } }));
    }
}

impl Web {
    // ----- A torrent's own file, from a site -----

    /// Whether the file question `request` is about is a torrent's.
    pub(in super::super) fn asks_for_torrent(&self, request: u64) -> bool {
        let asks = self.common.asks.borrow();
        let Some((_, Pending::Download(args, ..))) = asks.pending.get(&request) else {
            return false;
        };
        let mut total = 0i64;
        // SAFETY: Reads the event's own arguments, on this thread.
        let (kind, name) = unsafe {
            let op = args.DownloadOperation();
            let kind = op.map(|op| (op.TotalBytesToReceive(&mut total), read(|out| op.MimeType(out))).1).unwrap_or_default();
            (kind, read(|out| args.ResultFilePath(out)))
        };
        // One that says it weighs more than any of them is not one.
        is_torrent(&kind, &name) && total <= MOST_BYTES as i64
    }

    /// Has the engine bring that file, only to be read: it goes to no list, and nowhere the person
    /// sees. [`TorrentNews::File`] says when it is in.
    pub(in super::super) fn bring_torrent_file(&self, request: u64) {
        let pending = self.common.asks.borrow_mut().pending.remove(&request);
        let Some((page, Pending::Download(args, deferral, _))) = pending else {
            return;
        };
        let folder = std::env::temp_dir().join("sonari-torrents");
        let _ = std::fs::create_dir_all(&folder);
        let key = self.common.next_key();
        let path = folder.join(format!("{}-{key}.torrent", std::process::id())).to_string_lossy().into_owned();
        let line = self.pages.get(&page).map_or_else(|| super::Line::new(self.owner()), |page| page.line.clone());
        let tell = line.teller();
        let ops = self.common.downloads.clone();
        // SAFETY: The event's own arguments and deferral, and the download it starts, on this thread.
        unsafe {
            let _ = args.SetHandled(true);
            let _ = args.SetResultFilePath(&HSTRING::from(path.as_str()));
            if let Ok(op) = args.DownloadOperation() {
                let mut token = 0i64;
                let _ = op.add_BytesReceivedChanged(
                    &BytesReceivedChangedEventHandler::create(Box::new(|op, _| {
                        let mut got = 0i64;
                        // Its site did not say how big it is.
                        if let Some(op) = op.filter(|op| op.BytesReceived(&mut got).is_ok() && got > MOST_BYTES as i64) {
                            let _ = op.Cancel();
                        }
                        Ok(())
                    })),
                    &mut token,
                );
                let _ = op.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |sender, _| {
                        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                        let said = sender.is_some_and(|op| op.State(&mut state).is_ok());
                        if said && state != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                            let whole = state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;
                            tell(Note::Torrent(TorrentNews::File { page, path: whole.then(|| path.clone()) }));
                            ops.borrow_mut().remove(&key);
                        }
                        Ok(())
                    })),
                    &mut token,
                );
                // Its page stays for as long as it comes.
                self.common.download_pages.borrow_mut().insert(key, page);
                self.common.downloads.borrow_mut().insert(key, op);
            }
            let _ = deferral.Complete();
        }
    }
}

impl Web {
    /// Whether what page `tab` opens now is the person's doing.
    pub(in super::super) fn is_touched(&self, tab: u64) -> bool {
        self.page(tab).is_some_and(|page| page.line.touch.is_fresh(Instant::now()))
    }

    /// Whether the person clicked in page `tab`, or pressed Enter or Space there, after `then`.
    pub(in super::super) fn is_touched_since(&self, tab: u64, then: Instant) -> bool {
        self.page(tab).is_some_and(|page| page.line.touch.is_after(then))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk() -> Arc<Talk> {
        Arc::new(Talk { run: 1, told: Mutex::default(), changed: Condvar::new() })
    }

    #[test]
    fn a_program_that_goes_hears_nothing_more() {
        let one = talk();
        assert!(one.tell(Order::Leave));
        assert_eq!(one.next(), Some(Order::Leave));
        one.leave();
        // What it was told before is said to it first.
        assert!(one.tell(Order::Pause { hash: "a".into() }));
        assert_eq!(one.next(), Some(Order::Pause { hash: "a".into() }));
        assert_eq!(one.next(), None);
        assert!(!one.tell(Order::Leave), "another one is started for it");
        assert!(!one.ended(), "it was asked to");
    }

    #[test]
    fn a_program_that_breaks_is_told_from_one_that_was_let_go() {
        let one = talk();
        assert!(one.ended() && one.next().is_none());
        assert!(!one.tell(Order::Leave));
    }

    #[test]
    fn of_how_a_torrent_goes_only_the_last_word_is_kept() {
        let (mail, post) = (Mail::default(), Post::default());
        let is = |hash: &str, received| Word::Said(Said::Is { hash: hash.into(), now: Now { received, ..Now::default() } });
        for (hash, received) in [("a", 1), ("b", 1), ("a", 2)] {
            mail.put(false, is(hash, received), &post);
        }
        mail.put(true, is("a", 3), &post);
        assert_eq!(*mail.words.lock().unwrap(), [(false, is("b", 1)), (false, is("a", 2)), (true, is("a", 3))]);
    }

    #[test]
    fn a_program_with_nothing_moving_waits_to_be_told() {
        let one = talk();
        one.rest(true);
        let (other, start) = (one.clone(), Instant::now());
        let tells = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            other.tell(Order::GoOn { hash: "a".into() })
        });
        assert_eq!(one.next(), Some(Order::GoOn { hash: "a".into() }));
        assert!(tells.join().unwrap() && start.elapsed() < IDLE);
    }
}
