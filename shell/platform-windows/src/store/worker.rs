//! What the store does out of the window's thread: asks the sources, fetches pictures, and gets,
//! updates and takes out apps, one at a time.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use shell_core::{IconBitmap, Language};
use store_core::{App, AppId, Details, Local, Opens, Source, Work, joined, together};
use store_winget::{Failure, Winget};

use super::held::{Held, held};
use super::page::Ask;
use super::pictures::Want;
use super::sources::{self, Answer};
use crate::app_window::AppWakeHandle;
use crate::tracker::ComStaGuard;
use crate::web::Server;

/// What a job came to, for the window.
pub(super) enum Told {
    /// `None`: nobody could be reached.
    Answer(Ask, Option<Answer>),
    /// What a search found, and whether all the sources answered.
    Found { words: String, apps: Option<Vec<App>>, last: bool },
    Here(Vec<Local>, Vec<Opens>),
    Picture(Want, Option<IconBitmap>),
    Work(AppId, Work),
    /// `held`: of an app whose own installer gave up, who has files of it open.
    Done { app: AppId, deed: Deed, failure: Option<Failure>, held: Held },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Deed {
    Get,
    Update,
    Remove,
}

/// An app to get, to update or to take out.
#[derive(Clone, Debug)]
pub(super) struct Job {
    pub app: AppId,
    pub deed: Deed,
    /// By what name its source does it: the package's at the Store, winget's own.
    pub named: String,
    pub by: Source,
    /// The user read what the app's maker wants accepted, and accepted it.
    pub accepted: bool,
    pub stop: Arc<AtomicBool>,
}

/// A picture to fetch, and what is known of the app it is of.
pub(super) struct Fetch {
    pub want: Want,
    pub app: Option<App>,
    pub details: Option<Details>,
    pub opens: Option<String>,
}

/// Jobs that several threads take, the newest first: they are for what is on the window now.
struct Line<T> {
    jobs: Mutex<VecDeque<T>>,
    more: Condvar,
}

impl<T: Send + 'static> Line<T> {
    /// Takes out the jobs that are `it` and that nobody began yet.
    fn withdraw(&self, it: impl Fn(&T) -> bool) -> Vec<T> {
        let mut line = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
        let (out, left) = line.drain(..).partition::<Vec<T>, _>(it);
        line.extend(left);
        out
    }

    fn new() -> Arc<Self> {
        Arc::new(Self { jobs: Mutex::new(VecDeque::new()), more: Condvar::new() })
    }

    fn put(&self, jobs: Vec<T>, first: bool) {
        if jobs.is_empty() {
            return;
        }
        let mut line = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
        if first {
            jobs.into_iter().rev().for_each(|job| line.push_front(job));
        } else {
            line.extend(jobs);
        }
        self.more.notify_all();
    }

    fn take(&self) -> T {
        let mut line = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            match line.pop_front() {
                Some(job) => return job,
                None => line = self.more.wait(line).unwrap_or_else(PoisonError::into_inner),
            }
        }
    }
}

/// Tells the window something, and wakes it.
#[derive(Clone)]
struct Teller {
    to: Sender<Told>,
    wake: AppWakeHandle,
}

impl Teller {
    fn tell(&self, told: Told) {
        if self.to.send(told).is_ok() {
            self.wake.wake();
        }
    }
}

enum Question {
    Ask(Ask),
    Search(String, Lang),
}

type Lang = Language;

pub(super) struct Worker {
    store: Arc<Line<(Question, Lang)>>,
    winget: Arc<Line<(Question, Lang)>>,
    pictures: Arc<Line<Fetch>>,
    /// Jobs whose file is still to come: several at a time.
    parcels: Arc<Line<Job>>,
    /// Apps are put in place one by one; each with the file that came for it.
    jobs: Arc<Line<(Job, Option<PathBuf>)>>,
    look: Sender<Language>,
    pub told: Receiver<Told>,
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) {
    // Without a thread there are fewer answers; the window goes on.
    let _ = std::thread::Builder::new().name(format!("mako-store-{name}")).spawn(work);
}

impl Worker {
    pub(super) fn start(wake: AppWakeHandle) -> Self {
        let (to, told) = mpsc::channel();
        let teller = Teller { to, wake };
        let (look, looks) = mpsc::channel();
        let worker = Self {
            store: Line::new(),
            winget: Line::new(),
            pictures: Line::new(),
            parcels: Line::new(),
            jobs: Line::new(),
            look,
            told,
        };
        for _ in 0..3 {
            let (line, teller) = (worker.store.clone(), teller.clone());
            thread("ask", move || {
                loop {
                    let (question, lang) = line.take();
                    ask_store(question, lang, &teller);
                }
            });
        }
        for _ in 0..4 {
            let (line, teller) = (worker.pictures.clone(), teller.clone());
            thread("picture", move || {
                let _com = ComStaGuard::init();
                loop {
                    let Fetch { want, app, details, opens } = line.take();
                    let picture = sources::picture(&want, app.as_ref(), details.as_ref(), opens.as_deref());
                    teller.tell(Told::Picture(want, picture));
                }
            });
        }
        let (line, told_by) = (worker.winget.clone(), teller.clone());
        thread("winget", move || {
            let mut winget = None;
            loop {
                let (question, lang) = line.take();
                ask_winget(&mut winget, question, lang, &told_by);
            }
        });
        let told_by = teller.clone();
        thread("here", move || look_through(&looks, &told_by));
        for _ in 0..3 {
            let (parcels, jobs, teller) = (worker.parcels.clone(), worker.jobs.clone(), teller.clone());
            thread("bring", move || {
                loop {
                    let job = parcels.take();
                    let file = bring_for(&job, &teller);
                    if job.stop.load(Ordering::Relaxed) {
                        let failure = Some(Failure::Stopped);
                        teller.tell(Told::Done { app: job.app, deed: job.deed, failure, held: Held::default() });
                    } else {
                        // It has its file by now, or winget gets it.
                        teller.tell(Told::Work(job.app.clone(), Work::Waiting));
                        jobs.put(vec![(job, file)], false);
                    }
                }
            });
        }
        let line = worker.jobs.clone();
        thread("get", move || {
            loop {
                let (job, file) = line.take();
                let failure = if job.stop.load(Ordering::Relaxed) { Err(Failure::Stopped) } else { do_it(&job, &teller) };
                // winget lets go of the file it used. One that is still there was not it.
                if let Some(file) = file.filter(|_| failure.is_ok() || job.stop.load(Ordering::Relaxed)) {
                    let _ = std::fs::remove_file(file);
                }
                let gave_up = matches!(failure, Err(Failure::Installer(_)));
                let held = if gave_up { held(&job.named) } else { Held::default() };
                teller.tell(Told::Done { app: job.app, deed: job.deed, failure: failure.err(), held });
            }
        });
        thread("tidy", sources::tidy_up);
        worker
    }

    /// Asks a source. What it said before comes at once, and what it says now after that.
    pub(super) fn ask(&self, asks: Vec<Ask>, lang: Language, first: bool) {
        let (winget, store): (Vec<Ask>, Vec<Ask>) = asks
            .into_iter()
            .partition(|ask| matches!(ask, Ask::Page(id) | Ask::Alike(id) if id.source == Source::Winget));
        let question = |ask| (Question::Ask(ask), lang);
        self.store.put(store.into_iter().map(question).collect(), first);
        self.winget.put(winget.into_iter().map(question).collect(), first);
    }

    pub(super) fn search(&self, words: &str, lang: Language) {
        self.store.put(vec![(Question::Search(words.to_string(), lang), lang)], true);
    }

    pub(super) fn fetch(&self, pictures: Vec<Fetch>) {
        self.pictures.put(pictures, true);
    }

    pub(super) fn run(&self, job: Job) {
        if job.by == Source::Winget && job.deed != Deed::Remove {
            self.parcels.put(vec![job], false);
        } else {
            self.jobs.put(vec![(job, None)], false);
        }
    }

    /// Lets go of a job that is still in line. Whether it was: one that began has to be stopped.
    pub(super) fn withdraw(&self, app: &AppId) -> bool {
        let waiting = self.jobs.withdraw(|(job, _)| job.app == *app);
        for file in waiting.iter().filter_map(|(_, file)| file.as_ref()) {
            let _ = std::fs::remove_file(file);
        }
        !waiting.is_empty() || !self.parcels.withdraw(|job| job.app == *app).is_empty()
    }

    /// Looks through this PC again.
    pub(super) fn look(&self, lang: Language) {
        let _ = self.look.send(lang);
    }
}

fn ask_store(question: Question, lang: Language, teller: &Teller) {
    match question {
        Question::Ask(ask) => {
            let old = sources::remembered(&ask, lang);
            // An app of this PC, by its package: which one it is at the Store does not change.
            let settled = matches!(&ask, Ask::Page(id) if id.id.contains('_'));
            let fresh = old.as_ref().is_some_and(|(_, fresh)| *fresh || settled);
            let had = old.is_some();
            if let Some((answer, _)) = old {
                teller.tell(Told::Answer(ask.clone(), Some(answer)));
            }
            if !fresh {
                let answer = sources::fetched(&ask, lang);
                if answer.is_some() || !had {
                    teller.tell(Told::Answer(ask, answer));
                }
            }
        }
        Question::Search(words, lang) => {
            // Both at the same time; the Store's answer waits for winget's a little, so that an app
            // that both have is there once from the start.
            let (to, winget) = mpsc::channel();
            let asked = words.clone();
            thread("search", move || {
                let _ = to.send(Winget::start().and_then(|mut winget| winget.search(&asked, 40)));
            });
            let store = sources::search_store(&words, lang);
            let other = winget.recv_timeout(Duration::from_millis(1200));
            let (store, reached) = (store.clone().unwrap_or_default(), store.is_some());
            match other {
                Ok(Ok(other)) => teller.tell(Told::Found { words, apps: Some(together(store, other)), last: true }),
                Ok(Err(_)) => teller.tell(Told::Found { words, apps: reached.then_some(store), last: true }),
                Err(_) => {
                    if reached {
                        teller.tell(Told::Found { words: words.clone(), apps: Some(store.clone()), last: false });
                    }
                    let other = winget.recv_timeout(Duration::from_secs(30)).ok().and_then(Result::ok);
                    let apps = (reached || other.is_some()).then(|| together(store, other.unwrap_or_default()));
                    teller.tell(Told::Found { words, apps, last: true });
                }
            }
        }
    }
}

fn ask_winget(winget: &mut Option<Winget>, question: Question, lang: Language, teller: &Teller) {
    let Question::Ask(ask) = question else { return };
    let answer = match &ask {
        Ask::Page(id) => {
            if winget.is_none() {
                *winget = Winget::start().ok();
            }
            let page = winget.as_mut().map(|winget| winget.page(&id.id, lang.code()));
            if matches!(page, Some(Err(Failure::Other(_)))) {
                // Its program may have ended meanwhile: the next question starts it again.
                *winget = None;
            }
            page.and_then(Result::ok).map(|page| Answer::Page(Box::new(page)))
        }
        // Winget knows of nothing alike.
        _ => Some(Answer::Apps(Vec::new())),
    };
    teller.tell(Told::Answer(ask, answer));
}

/// Finds what this PC has each time it is asked to.
fn look_through(looks: &Receiver<Language>, teller: &Teller) {
    let _com = ComStaGuard::init();
    let mut newer: Vec<Local> = Vec::new();
    let mut winget: Vec<Local> = Vec::new();
    let mut asked_for_newer = false;
    while let Ok(mut lang) = looks.recv() {
        // Asked for several times meanwhile: once is enough.
        while let Ok(again) = looks.try_recv() {
            lang = again;
        }
        // Busy, it may not answer at once; without it, all would seem up to date.
        for turn in 0..3 {
            std::thread::sleep(Duration::from_millis(700 * turn));
            if let Ok(all) = Winget::start().and_then(|mut winget| winget.installed()) {
                winget = all;
                break;
            }
        }
        let opens = sources::opens(lang);
        let tell = |newer: &[Local]| {
            let mut store = sources::store_here(false);
            for one in newer {
                // Unless it has been updated since.
                let old = |local: &&mut Local| local.app.id == one.app.id && local.here.version == one.here.version;
                if let Some(local) = store.iter_mut().find(old) {
                    local.here.newer.clone_from(&one.here.newer);
                }
            }
            teller.tell(Told::Here(joined(winget.clone(), store), opens.clone()));
        };
        tell(&newer);
        if !asked_for_newer {
            asked_for_newer = true;
            newer = sources::store_here(true);
            if !newer.is_empty() {
                tell(&newer);
            }
        }
    }
}

/// Gets the file that a job of winget's is going to need, and puts it where winget looks for it.
/// Whatever goes wrong here, winget gets it in its own way.
fn bring_for(job: &Job, teller: &Teller) -> Option<PathBuf> {
    if job.stop.load(Ordering::Relaxed) {
        return None;
    }
    let parcel = Winget::start().and_then(|mut winget| winget.parcel(&job.named, job.deed == Deed::Update, job.accepted));
    let parcel = parcel.ok()??;
    let (host, path) = sources::parts(&parcel.url)?;
    let part = |part| teller.tell(Told::Work(job.app.clone(), Work::Coming(part)));
    super::parcel::bring(&Server::https(host), &path, &parcel.place, &job.stop, part).then_some(parcel.place)
}

fn do_it(job: &Job, teller: &Teller) -> Result<(), Failure> {
    let (app, tell) = (job.app.clone(), teller.clone());
    let progress = move |work| tell.tell(Told::Work(app.clone(), work));
    match (job.deed, job.by) {
        (Deed::Remove, _) => {
            progress(Work::Leaving);
            Winget::start()?.remove(&job.named, &job.stop)
        }
        (_, Source::Winget) => Winget::start()?.install(&job.named, job.accepted, &job.stop, progress),
        (Deed::Update, Source::Store) => store_does(&["update", &job.named, "--apply"], &job.stop, progress),
        (_, Source::Store) => store_does(&["install", &job.named], &job.stop, progress),
    }
}

/// Has the Store's program get an app, and follows what it says of it.
fn store_does(args: &[&str], stop: &AtomicBool, progress: impl Fn(Work)) -> Result<(), Failure> {
    let mut child = sources::ask_store(args).ok_or(Failure::Missing)?;
    let output = child.stdout.take().ok_or(Failure::Missing)?;
    let (to, lines) = mpsc::channel();
    thread("listen", move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if to.send(line).is_err() {
                break;
            }
        }
    });
    let mut failure = None;
    loop {
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => match said(&line) {
                Some(Said::Part(part)) if part >= 1.0 => progress(Work::Placing),
                Some(Said::Part(part)) => progress(Work::Coming(part)),
                Some(Said::Failed(why)) => failure = Some(why),
                None => {}
            },
            Err(mpsc::RecvTimeoutError::Timeout) if stop.load(Ordering::Relaxed) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Failure::Stopped);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let ended = child.wait().map_err(|_| Failure::Missing)?;
    match (ended.success(), failure) {
        (true, None) => Ok(()),
        (_, Some(why)) => Err(why),
        (false, None) => Err(Failure::Other(ended.code().unwrap_or_default().to_string())),
    }
}

#[derive(Debug, PartialEq)]
enum Said {
    Part(f32),
    Failed(Failure),
}

/// What a line of the Store's program says: how much of the app came, or why it does not.
fn said(line: &str) -> Option<Said> {
    let line: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let data = line.get("data")?;
    if line.get("type").and_then(|kind| kind.as_str()) == Some("error") {
        let code = data.get("code").and_then(|code| code.as_str()).unwrap_or_default();
        return Some(Said::Failed(match code {
            "product_not_found" => Failure::NotFound,
            code => Failure::Other(code.to_string()),
        }));
    }
    let part = ["progress", "percent", "percentage", "progressPercent", "percentComplete"]
        .iter()
        .find_map(|name| data.get(name)?.as_f64())?;
    Some(Said::Part((if part > 1.0 { part / 100.0 } else { part }).clamp(0.0, 1.0) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_questions_are_answered_first() {
        let line = Line::new();
        line.put(vec![1, 2], true);
        line.put(vec![3, 4], true);
        line.put(vec![5], false);
        assert_eq!([0; 5].map(|_| line.take()), [3, 4, 1, 2, 5]);
    }

    #[test]
    fn a_job_that_nobody_began_can_be_taken_back() {
        let line = Line::new();
        line.put(vec!["one", "two", "three"], false);
        assert_eq!(line.withdraw(|&job| job == "two"), ["two"]);
        assert!(line.withdraw(|&job| job == "two").is_empty(), "it is there no more");
        assert_eq!([line.take(), line.take()], ["one", "three"]);
    }

    #[test]
    fn the_stores_program_says_how_far_it_is_and_why_it_stops() {
        assert_eq!(said(r#"{"type":"progress","data":{"percent":40}}"#), Some(Said::Part(0.4)));
        assert_eq!(said(r#"{"type":"progress","data":{"progress":0.25}}"#), Some(Said::Part(0.25)));
        assert_eq!(
            said(r#"{"type":"error","data":{"code":"command_failed","message":"no"}}"#),
            Some(Said::Failed(Failure::Other("command_failed".into())))
        );
        assert_eq!(said(r#"{"type":"completed","data":{"status":"succeeded"}}"#), None);
        assert_eq!(said("not json"), None);
    }
}
