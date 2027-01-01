//! What comes, what is looked at and what rests. One task hears everything and holds all there is to
//! know; what takes long (finding a link's details, looking a file over, giving it its name) is done by
//! others, which tell it when they are done ([`Work`]).
//!
//! The sockets: connections only go out, and nothing listens for others to come in. What goes by UDP
//! leaves from a port that Windows picks. That is meant to keep Windows' firewall from asking; it was tried
//! on this PC alone, never on a real network. No port of the router is opened.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use librqbit::api::TorrentIdOrHash;
use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ConnectionOptions, DhtSessionConfig, ListenerMode, ListenerOptions, ManagedTorrent, Session, SessionOptions,
    SessionPersistenceConfig, TorrentStatsState,
};
use shell_core::sonari::downloads::Stopped;
use shell_core::sonari::torrents::{Magnet, Now, Order, Refused, Rules, Said, Source, is_torrent_file};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::{OnceCell, oneshot};
use tokio::task::JoinHandle;

use crate::details::{self, Details};
use crate::notes::{Note, Notes};
use crate::place::{Place, Shelves};
use crate::{Hands, Heard, Say};

/// How often it is said how the torrents go, and how often it is written down.
const TICK: Duration = Duration::from_millis(400);
const NOTED_EVERY: Duration = Duration::from_secs(5);
/// How long with nobody to get it from until that is said, and with somebody who gives nothing.
const ALONE_AFTER: Duration = Duration::from_secs(20);
const DRY_AFTER: Duration = Duration::from_secs(60);
/// How long until it is said that nobody told what is in a link, and how long everybody who was
/// asked is let be.
const SLOW_AFTER: Duration = Duration::from_secs(30);
const LOOKS_AGAIN_IN: Duration = Duration::from_secs(5);
/// People one torrent speaks to at once.
const MOST_PEERS: usize = 100;

type Hash = String;

/// What the others say to the one that holds everything.
pub(crate) enum Work {
    Looked { look: u64, details: Result<(Details, Vec<SocketAddr>), Refused> },
    /// Nobody said what is in it for a while; it goes on asking.
    Slow { look: u64 },
    /// Torrent `hash` was handed to the engine.
    Began { hash: Hash, run: u64, begun: Result<Begun, Fault> },
    /// It took its name, or could not.
    Finished { hash: Hash, run: u64, at: Result<PathBuf, Stopped> },
}

pub(crate) struct Begun {
    managed: Arc<ManagedTorrent>,
    place: Arc<Place>,
    note: Note,
}

pub(crate) enum Fault {
    Refused(Refused),
    Stopped(Stopped),
}

/// Where a torrent is in its life.
enum Stage {
    /// Its details, or its place on the disk, are being seen to. With this let go, it asks for its
    /// details no more.
    Begins { _asks: oneshot::Sender<()> },
    /// It was dropped as it began: it goes once that is done. Then it may begin anew.
    Unwanted(Option<(Source, Option<Note>)>),
    /// It comes, or rests.
    Comes(Begun),
    /// Whole, it takes its name.
    Ends(Begun),
    /// Others still get it from here.
    Shared(Begun),
}

struct Torrent {
    /// One for each time it began: what another time says is not heard.
    run: u64,
    stage: Stage,
    rests: bool,
    said: Now,
    /// When bytes last came, and when somebody who has it was last there.
    came: Instant,
    met: Instant,
    noted: Instant,
}

pub(crate) struct Engine {
    hands: Hands,
    tell: UnboundedSender<Heard>,
    say: Say,
    net: Net,
    looks: HashMap<u64, JoinHandle<()>>,
    /// What was looked at and may be brought, until it is, or is not wanted: its details, and who had
    /// it.
    known: HashMap<u64, (Details, Vec<SocketAddr>)>,
    torrents: HashMap<Hash, Torrent>,
    runs: u64,
}

impl Engine {
    pub(crate) fn new(hands: Hands, tell: UnboundedSender<Heard>, say: Say) -> Self {
        Self {
            hands,
            tell,
            say,
            net: Net { notes: Notes::new(None), near: false, rules: Rules::default(), session: Arc::default(), next: Arc::default() },
            looks: HashMap::new(),
            known: HashMap::new(),
            torrents: HashMap::new(),
            runs: 0,
        }
    }

    pub(crate) async fn work(mut self, mut hear: UnboundedReceiver<Heard>) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            // With all of them at rest nothing wakes it but an order.
            let moves = self.torrents.values().any(|t| matches!(t.stage, Stage::Comes(_)) && !t.rests);
            tokio::select! {
                heard = hear.recv() => match heard {
                    None | Some(Heard::Order(Order::Leave)) => break,
                    Some(Heard::Order(order)) => self.told(order).await,
                    Some(Heard::Work(work)) => self.done(work).await,
                },
                _ = tick.tick(), if moves => self.look_at_them().await,
            }
        }
        self.leave().await;
    }

    fn says(&self, said: Said) {
        let _ = self.say.send(said);
    }

    async fn told(&mut self, order: Order) {
        match order {
            Order::Begin { notes, near } => (self.net.notes, self.net.near) = (Notes::new(notes.map(PathBuf::from)), near),
            Order::Rules(rules) => self.ruled(rules).await,
            Order::Look { look, source } => self.look(look, source),
            Order::LookNoMore { look } => {
                self.known.remove(&look);
                if let Some(work) = self.looks.remove(&look) {
                    work.abort();
                }
            }
            Order::Bring { hash, source, folder, name, chosen } => {
                self.begin(hash, source, Some(Note { folder, name, chosen, ..Note::default() }));
            }
            Order::Pause { hash } => self.pause(&hash).await,
            Order::GoOn { hash } => self.go_on(hash).await,
            Order::Drop { hash } => self.drop_it(&hash).await,
            Order::Leave => {}
        }
    }

    async fn done(&mut self, work: Work) {
        match work {
            Work::Looked { look, details } => {
                if self.looks.remove(&look).is_none() {
                    return;
                }
                match details {
                    Ok((details, who)) => {
                        self.says(Said::Found { look, found: details.found.clone() });
                        self.known.insert(look, (details, who));
                    }
                    Err(why) => self.says(Said::NotFound { look, why }),
                }
            }
            Work::Slow { look } => {
                if self.looks.contains_key(&look) {
                    self.says(Said::Slow { look });
                }
            }
            Work::Began { hash, run, begun } => self.began(hash, run, begun).await,
            Work::Finished { hash, run, at } => self.finished(&hash, run, at).await,
        }
    }

    // ----- Details -----

    fn look(&mut self, look: u64, source: Source) {
        let (net, tell) = (self.net.clone(), self.tell.clone());
        let work = tokio::spawn(async move {
            let told = tell.clone();
            let slow = async {
                tokio::time::sleep(SLOW_AFTER).await;
                let _ = told.send(Heard::Work(Work::Slow { look }));
                std::future::pending::<()>().await
            };
            let details = tokio::select! {
                details = net.details(source) => details,
                () = slow => return,
            };
            let _ = tell.send(Heard::Work(Work::Looked { look, details }));
        });
        self.looks.insert(look, work);
    }

    // ----- Coming -----

    /// Has torrent `hash` come from `source`, to where `to` says or, with none, where it was going.
    fn begin(&mut self, hash: Hash, source: Source, to: Option<Note>) {
        match self.torrents.get_mut(&hash) {
            Some(Torrent { stage: Stage::Unwanted(anew), .. }) => {
                *anew = Some((source, to));
                return;
            }
            Some(_) => return,
            None => {}
        }
        self.runs += 1;
        let run = self.runs;
        let looked = self.known.iter().find(|(_, (details, _))| details.found.hash == hash).map(|(look, _)| *look);
        let known = looked.and_then(|look| self.known.remove(&look));
        let (net, hands, tell) = (self.net.clone(), self.hands, self.tell.clone());
        let whose = hash.clone();
        let (goes, gone) = oneshot::channel();
        tokio::spawn(async move {
            let begun = net.bring(&hash, source, to, known, hands, gone).await;
            let _ = tell.send(Heard::Work(Work::Began { hash, run, begun }));
        });
        let now = Instant::now();
        let said = Now { checking: true, ..Now::default() };
        self.torrents.insert(whose, Torrent { run, stage: Stage::Begins { _asks: goes }, rests: false, said, came: now, met: now, noted: now });
    }

    async fn began(&mut self, hash: Hash, run: u64, begun: Result<Begun, Fault>) {
        // What it goes by may have changed since the engine was made.
        self.limit();
        if self.torrents.get(&hash).is_some_and(|t| t.run == run && matches!(t.stage, Stage::Unwanted(_))) {
            if let Ok(begun) = begun {
                self.let_go(&begun.managed).await;
                begun.place.erase();
            }
            self.net.notes.forget(&hash);
            if let Some(Torrent { stage: Stage::Unwanted(Some((source, to))), .. }) = self.torrents.remove(&hash) {
                self.begin(hash, source, to);
            }
            return;
        }
        let Some(torrent) = self.torrents.get_mut(&hash).filter(|t| t.run == run) else {
            return;
        };
        match begun {
            Ok(begun) => {
                let managed = begun.managed.clone();
                (torrent.stage, torrent.came, torrent.met) = (Stage::Comes(begun), Instant::now(), Instant::now());
                if torrent.rests
                    && let Some(session) = self.net.session.get()
                {
                    let _ = session.pause(&managed).await;
                    self.says(Said::Paused { hash });
                }
            }
            Err(fault) => {
                self.torrents.remove(&hash);
                self.says(match fault {
                    Fault::Refused(why) => Said::Refused { hash, why },
                    Fault::Stopped(why) => Said::Stopped { hash, why },
                });
            }
        }
    }

    /// Sees how each torrent goes.
    async fn look_at_them(&mut self) {
        let (mut whole, mut broke, mut said) = (Vec::new(), Vec::new(), Vec::new());
        for (hash, torrent) in &mut self.torrents {
            let Stage::Comes(begun) = &torrent.stage else {
                continue;
            };
            if torrent.rests {
                continue;
            }
            let stats = begun.managed.stats();
            let mut now = Now { total: begun.place.total(), moved: torrent.said.moved, received: torrent.said.received.max(begun.note.received), ..Now::default() };
            match stats.state {
                TorrentStatsState::Error => {
                    broke.push(hash.clone());
                    continue;
                }
                TorrentStatsState::Initializing { .. } => now.checking = true,
                TorrentStatsState::Paused => continue,
                TorrentStatsState::Live => {
                    now.received = begun.place.received(&stats.file_progress).min(now.total);
                    if stats.finished {
                        whole.push(hash.clone());
                        continue;
                    }
                    if let Some(live) = &stats.live {
                        now.moved = live.snapshot.fetched_bytes;
                        if live.snapshot.peer_stats.live > 0 {
                            torrent.met = Instant::now();
                        }
                    }
                    if now.moved != torrent.said.moved {
                        torrent.came = Instant::now();
                    }
                    now.alone = torrent.came.elapsed() > ALONE_AFTER && torrent.met.elapsed() > ALONE_AFTER || torrent.came.elapsed() > DRY_AFTER;
                    if torrent.noted.elapsed() > NOTED_EVERY {
                        torrent.noted = Instant::now();
                        self.net.notes.write(hash, &Note { received: now.received, total: now.total, rests: false, ..begun.note.clone() });
                    }
                }
            }
            if now != torrent.said {
                torrent.said = now;
                said.push(Said::Is { hash: hash.clone(), now });
            }
        }
        for one in said {
            self.says(one);
        }
        for hash in broke {
            self.broke(hash).await;
        }
        for hash in whole {
            self.end(hash).await;
        }
    }

    /// The engine could not go on with it. What is there stays, to go on from.
    async fn broke(&mut self, hash: Hash) {
        let Some(Torrent { stage: Stage::Comes(begun), said, .. }) = self.torrents.remove(&hash) else {
            return;
        };
        self.let_go(&begun.managed).await;
        begun.place.shut();
        self.net.notes.write(&hash, &Note { received: said.received, total: begun.place.total(), rests: true, ..begun.note });
        self.says(Said::Stopped { hash, why: begun.place.take_broke().unwrap_or_default() });
    }

    /// Takes a torrent from the engine, and leaves what it wrote down of it.
    async fn let_go(&self, managed: &Arc<ManagedTorrent>) {
        let Some(session) = self.net.session.get() else {
            return;
        };
        let _ = session.pause(managed).await;
        // It deletes its notes with the torrent. What they say is true: a piece is in them only once it
        // was read back.
        let bits = self.net.notes.at(&managed.info_hash().as_string(), "bitv");
        let held = bits.as_ref().and_then(|at| std::fs::read(at).ok());
        let _ = session.delete(TorrentIdOrHash::Id(managed.id()), false).await;
        if let (Some(at), Some(held)) = (bits, held) {
            let _ = std::fs::write(at, held);
        }
    }

    /// All that was chosen is in.
    async fn end(&mut self, hash: Hash) {
        let Some(mut torrent) = self.torrents.remove(&hash) else {
            return;
        };
        let Stage::Comes(begun) = torrent.stage else {
            return;
        };
        let total = begun.place.total();
        self.says(Said::Is { hash: hash.clone(), now: Now { received: total, total, moved: torrent.said.moved, ..Now::default() } });
        if let Some(session) = self.net.session.get() {
            // Nobody reads its files while they take their name.
            let _ = session.pause(&begun.managed).await;
        }
        let (place, run, tell) = (begun.place.clone(), torrent.run, self.tell.clone());
        torrent.stage = Stage::Ends(begun);
        self.torrents.insert(hash.clone(), torrent);
        tokio::task::spawn_blocking(move || {
            let at = place.finish();
            let _ = tell.send(Heard::Work(Work::Finished { hash, run, at }));
        });
    }

    async fn finished(&mut self, hash: &str, run: u64, at: Result<PathBuf, Stopped>) {
        if self.torrents.get(hash).is_none_or(|t| t.run != run) {
            return;
        }
        let Some(Torrent { run, stage: Stage::Ends(begun), rests, said, came, met, noted }) = self.torrents.remove(hash) else {
            return;
        };
        let hash = hash.to_string();
        // One that the engine does not take up again is whole all the same, and not said to be shared.
        let shared = match self.net.session.get() {
            Some(session) if self.net.rules.share && at.is_ok() => session.unpause(&begun.managed).await.is_ok(),
            _ => false,
        };
        if shared {
            self.net.notes.forget_but_edges(&hash);
            self.torrents.insert(hash.clone(), Torrent { run, stage: Stage::Shared(begun), rests, said, came, met, noted });
        } else {
            self.let_go(&begun.managed).await;
            begun.place.shut();
            match &at {
                Ok(_) | Err(Stopped::Blocked) => self.net.notes.forget(&hash),
                Err(_) => self.net.notes.write(&hash, &Note { received: begun.place.total(), total: begun.place.total(), rests: true, ..begun.note }),
            }
        }
        self.says(match at {
            Ok(path) => Said::Whole { hash, path: path.to_string_lossy().into_owned(), shared },
            Err(why) => Said::Stopped { hash, why },
        });
    }

    // ----- What it is told of one -----

    async fn pause(&mut self, hash: &str) {
        let Some(torrent) = self.torrents.get_mut(hash).filter(|t| !t.rests) else {
            return;
        };
        torrent.rests = true;
        if let (Stage::Comes(begun), Some(session)) = (&torrent.stage, self.net.session.get()) {
            let _ = session.pause(&begun.managed).await;
            begun.place.shut();
            self.net.notes.write(hash, &Note { received: torrent.said.received, total: begun.place.total(), rests: true, ..begun.note.clone() });
            self.says(Said::Paused { hash: hash.to_string() });
        }
    }

    async fn go_on(&mut self, hash: Hash) {
        let Some(torrent) = self.torrents.get_mut(&hash) else {
            // Of another day, or stopped: from what was written down.
            return self.begin(hash.clone(), Source::Known { hash, link: String::new() }, None);
        };
        if !std::mem::take(&mut torrent.rests) {
            return;
        }
        (torrent.came, torrent.met) = (Instant::now(), Instant::now());
        // What it had moved is counted anew by the engine.
        torrent.said.moved = 0;
        if let (Stage::Comes(begun), Some(session)) = (&torrent.stage, self.net.session.get()) {
            self.net.notes.write(&hash, &Note { received: torrent.said.received, total: begun.place.total(), rests: false, ..begun.note.clone() });
            let _ = session.unpause(&begun.managed).await;
        }
    }

    /// It is no longer wanted.
    async fn drop_it(&mut self, hash: &str) {
        if let Some(torrent) = self.torrents.get_mut(hash)
            && matches!(torrent.stage, Stage::Begins { .. } | Stage::Unwanted(_))
        {
            // What it does by then goes as it says that it began.
            torrent.stage = Stage::Unwanted(None);
            return;
        }
        match self.torrents.remove(hash).map(|t| t.stage) {
            Some(Stage::Shared(begun)) => {
                self.let_go(&begun.managed).await;
                begun.place.shut();
            }
            Some(Stage::Comes(begun) | Stage::Ends(begun)) => {
                self.let_go(&begun.managed).await;
                begun.place.erase();
            }
            Some(Stage::Begins { .. } | Stage::Unwanted(_)) => {}
            // Of another day.
            None => {
                if let (Some(note), Some(details)) = (self.net.notes.note(hash), self.net.notes.details(hash)) {
                    let to = Path::new(&note.folder).join(&note.name);
                    Place::new(self.hands, &details, to, note.chosen.as_deref(), self.net.notes.at(hash, "edges")).erase();
                }
            }
        }
        self.net.notes.forget(hash);
    }

    async fn ruled(&mut self, rules: Rules) {
        self.net.rules = rules;
        self.limit();
        if !rules.share {
            let shared: Vec<Hash> = self.torrents.iter().filter(|(_, t)| matches!(t.stage, Stage::Shared(_))).map(|(hash, _)| hash.clone()).collect();
            for hash in shared {
                self.drop_it(&hash).await;
            }
        }
    }

    fn limit(&self) {
        if let Some(session) = self.net.session.get() {
            session.ratelimits.set_download_bps(self.net.rules.down.and_then(NonZeroU32::new));
            session.ratelimits.set_upload_bps(self.net.rules.up.and_then(NonZeroU32::new));
        }
    }

    /// All of them stand still, and how far each is is written down.
    async fn leave(&mut self) {
        for (hash, torrent) in std::mem::take(&mut self.torrents) {
            let (Stage::Comes(begun) | Stage::Ends(begun) | Stage::Shared(begun)) = torrent.stage else {
                continue;
            };
            let of_now = matches!(begun.managed.stats().state, TorrentStatsState::Live | TorrentStatsState::Paused);
            if let Some(session) = self.net.session.get() {
                let _ = session.pause(&begun.managed).await;
            }
            begun.place.shut();
            if self.net.notes.note(&hash).is_some() {
                self.net.notes.write(&hash, &Note { received: torrent.said.received, total: begun.place.total(), rests: of_now, ..begun.note });
            }
        }
        if let Some(session) = self.net.session.get() {
            session.cancellation_token().cancel();
        }
        self.net.notes.tidy();
    }
}

/// The way to the network, and to the notes: what every torrent needs of the engine.
#[derive(Clone)]
struct Net {
    notes: Notes,
    near: bool,
    rules: Rules,
    session: Arc<OnceCell<Arc<Session>>>,
    /// The number the next torrent has there. Left to it, two handed over at once get one number, and
    /// the second is taken for the first.
    next: Arc<AtomicUsize>,
}

impl Net {
    /// The engine itself, made for the first torrent that needs the network.
    async fn session(&self) -> anyhow::Result<Arc<Session>> {
        self.session.get_or_try_init(|| self.start()).await.cloned()
    }

    async fn start(&self) -> anyhow::Result<Arc<Session>> {
        let anywhere = SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, 0));
        let folder = self.notes.folder();
        let options = SessionOptions {
            // The port is Windows' to pick, and nobody is remembered.
            dht: (!self.near).then_some(DhtSessionConfig { bootstrap_addrs: None, port: Some(0), persistence: None }),
            // By UDP alone: nothing listens for connections. Those that go out also go so.
            listen: Some(ListenerOptions {
                mode: ListenerMode::UtpOnly,
                listen_addr: if self.near { SocketAddr::from(([127, 0, 0, 1], 0)) } else { anywhere },
                enable_upnp_port_forwarding: false,
                ipv4_only: self.near,
                ..ListenerOptions::default()
            }),
            connect: Some(ConnectionOptions { enable_tcp: true, ..ConnectionOptions::default() }),
            // It would need a port of its own that others know.
            disable_local_service_discovery: true,
            persistence: folder.map(|folder| SessionPersistenceConfig::Json { folder: Some(folder.to_path_buf()) }),
            fastresume: folder.is_some(),
            ratelimits: LimitsConfig { upload_bps: self.rules.up.and_then(NonZeroU32::new), download_bps: self.rules.down.and_then(NonZeroU32::new) },
            peer_limit: Some(MOST_PEERS),
            ipv4_only: self.near,
            ..SessionOptions::default()
        };
        Session::new_with_opts(std::env::temp_dir(), options).await
    }

    /// What `source` has in it, and who has it.
    async fn details(&self, source: Source) -> Result<(Details, Vec<SocketAddr>), Refused> {
        let link = match source {
            Source::File(path) => return of_file(path).await.map(|details| (details, Vec::new())),
            Source::Known { hash, link } => match self.notes.details(&hash) {
                Some(details) => return Ok((details, Vec::new())),
                None => link,
            },
            Source::Magnet(link) => link,
        };
        // Said again, with only what was understood of it and may be asked.
        let magnet = Magnet::parse(&link)?;
        let session = self.session().await.map_err(|_| Refused::Engine)?;
        loop {
            let options = AddTorrentOptions { list_only: true, ..AddTorrentOptions::default() };
            match session.add_torrent(AddTorrent::from_url(magnet.link()), Some(options)).await {
                Ok(AddTorrentResponse::ListOnly(it)) => {
                    let details = details::read(&it.torrent_bytes)?;
                    return if details.found.hash == magnet.hash { Ok((details, it.seen_peers)) } else { Err(Refused::Broken) };
                }
                Ok(_) => return Err(Refused::Engine),
                // Everybody there was, was asked: there may be others later.
                Err(_) => tokio::time::sleep(LOOKS_AGAIN_IN).await,
            }
        }
    }

    /// Hands torrent `hash` to the engine, unless it is `gone` before its details are known.
    async fn bring(
        &self,
        hash: &str,
        source: Source,
        to: Option<Note>,
        known: Option<(Details, Vec<SocketAddr>)>,
        hands: Hands,
        gone: oneshot::Receiver<()>,
    ) -> Result<Begun, Fault> {
        let notes = &self.notes;
        let before = notes.note(hash);
        let (details, who) = match known {
            Some(known) => known,
            None => tokio::select! {
                details = self.details(source) => details.map_err(Fault::Refused)?,
                _ = gone => return Err(Fault::Stopped(Stopped::Unknown)),
            },
        };
        if details.found.hash != hash {
            return Err(Fault::Refused(Refused::Broken));
        }
        // Of another day it goes on where it was.
        let Some(note) = to.or_else(|| before.clone()) else {
            return Err(Fault::Stopped(Stopped::Unknown));
        };
        let goes_on = before.as_ref().is_some_and(|before| before.folder == note.folder && before.name == note.name && before.chosen == note.chosen);
        let place = Arc::new(Place::new(hands, &details, Path::new(&note.folder).join(&note.name), note.chosen.as_deref(), notes.at(hash, "edges")));
        let total = place.total();
        let there = place.is_there();
        if !goes_on || !there || before.as_ref().is_some_and(|before| !before.rests) {
            notes.doubt(hash);
        }
        let received = before.filter(|_| goes_on && there).map_or(0, |before| before.received);
        let note = Note { received, total, rests: false, ..note };
        notes.keep(&details);
        if (hands.room)(Path::new(&note.folder)).is_some_and(|room| room < total.saturating_sub(received)) {
            // It is there to go on with once there is room.
            notes.write(hash, &Note { rests: true, ..note });
            return Err(Fault::Stopped(Stopped::Space));
        }
        notes.write(hash, &note);
        let session = self.session().await.map_err(|_| Fault::Refused(Refused::Engine))?;
        let options = AddTorrentOptions {
            overwrite: true,
            preferred_id: Some(self.next.fetch_add(1, Ordering::Relaxed)),
            only_files: note.chosen.clone(),
            // Only written down: the files go where `place` says.
            output_folder: Some(note.folder.clone()),
            initial_peers: (!who.is_empty()).then_some(who),
            storage_factory: Some(Shelves::boxed_up(&place)),
            ..AddTorrentOptions::default()
        };
        let added = session.add_torrent(AddTorrent::from_bytes(details.bytes), Some(options)).await;
        match added {
            Ok(AddTorrentResponse::Added(_, managed)) => Ok(Begun { managed, place, note }),
            _ => Err(Fault::Stopped(place.take_broke().unwrap_or_default())),
        }
    }
}

async fn of_file(path: String) -> Result<Details, Refused> {
    let read = move || {
        use std::io::Read;
        if !is_torrent_file(&path) {
            return Err(Refused::Broken);
        }
        let mut bytes = Vec::new();
        let file = std::fs::File::open(&path).map_err(|_| Refused::Broken)?;
        file.take(shell_core::sonari::torrents::MOST_BYTES + 1).read_to_end(&mut bytes).map_err(|_| Refused::Broken)?;
        details::read(&bytes)
    };
    tokio::task::spawn_blocking(read).await.unwrap_or(Err(Refused::Engine))
}
