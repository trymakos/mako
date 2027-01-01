#![cfg(windows)]
#![forbid(unsafe_code)]
//! Sonari's engine of torrents: `mako-sonari.exe` run once more, by itself, with [`FLAG`]. It is there
//! only while there is a torrent, so that with none there is no thread, no socket and no memory of it;
//! and what a stranger wrote in a torrent is read here, where a fault takes no page with it.
//!
//! It is told what to do ([`Order`]) by its standard input and says how things are ([`Said`]) by its
//! standard output, a line of JSON each. When its input ends, it writes down where it is and goes.
//!
//! BitTorrent itself is `librqbit`'s. What is ours is what it is let do: where on the disk it may write
//! ([`place`]), which sockets it may open ([`engine`]) and whom a torrent may have it ask
//! ([`details`]).

mod details;
mod engine;
mod notes;
mod place;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::mpsc::Sender as Tell;
use std::time::Duration;

use shell_core::sonari::torrents::{Order, Said};
use tokio::sync::mpsc::unbounded_channel;

/// What has the program be the engine of torrents.
pub const FLAG: &str = "--torrents";

/// What only Windows can do, by whoever knows how.
#[derive(Clone, Copy)]
pub struct Hands {
    /// Tells Windows that the file came from the internet, and has the antivirus look at it unless it is
    /// `light`. False when it is not to be kept.
    pub vouch: fn(file: &Path, light: bool) -> bool,
    /// The file takes up only what is written in it.
    pub sparse: fn(&File),
    /// How many bytes are free where a folder is.
    pub room: fn(&Path) -> Option<u64>,
}

/// What the engine hears.
enum Heard {
    Order(Order),
    /// From a torrent's own work.
    Work(engine::Work),
}

/// Brings torrents until there is nothing more to hear.
pub fn run(hands: Hands) -> anyhow::Result<()> {
    let (tell, hear) = unbounded_channel();
    let orders = tell.clone();
    std::thread::Builder::new().name("sonari-orders".into()).spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            // One of a newer Sonari's is not known here.
            let Ok(order) = serde_json::from_str(&line) else {
                continue;
            };
            if orders.send(Heard::Order(order)).is_err() {
                return;
            }
        }
        let _ = orders.send(Heard::Order(Order::Leave));
    })?;
    let (say, said) = std::sync::mpsc::channel();
    let speaks = std::thread::Builder::new().name("sonari-says".into()).spawn(move || speak(&said))?;
    let runtime = runtime()?;
    runtime.block_on(engine::Engine::new(hands, tell, say).work(hear));
    runtime.shutdown_timeout(Duration::from_secs(1));
    // The last words are out before it goes.
    let _ = speaks.join();
    Ok(())
}

fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread().worker_threads(WORKERS).max_blocking_threads(8).thread_name("sonari-torrents").enable_all().build()
}

/// Threads that see to the connections; those that write to the disk come and go.
const WORKERS: usize = 3;

type Say = Tell<Said>;

fn speak(said: &std::sync::mpsc::Receiver<Said>) {
    let mut out = std::io::stdout().lock();
    for said in said {
        let Ok(line) = serde_json::to_string(&said) else {
            continue;
        };
        // Nobody hears: its input ends as well.
        if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
            return;
        }
    }
}
