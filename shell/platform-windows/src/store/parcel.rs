//! The file that puts an app in this PC, brought to where winget looks for it.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use crate::web::{self, Server, Streamed};

/// How it is marked: a file that came from the internet, for Windows to look into before it runs.
const FROM_THE_INTERNET: &[u8] = b"[ZoneTransfer]\r\nZoneId=3\r\n";

fn beside(place: &Path, end: &str) -> PathBuf {
    let mut name = OsString::from(place);
    name.push(end);
    PathBuf::from(name)
}

/// Gets the file at `path` of `server` and leaves it at `place`, which is named after its sum. Tells
/// `part` how much of it came, from 0 to 1. Whether it is there, whole: nothing is left otherwise.
pub(super) fn bring(server: &Server, path: &str, place: &Path, stop: &AtomicBool, part: impl Fn(f32)) -> bool {
    if place.is_file() {
        return true;
    }
    let (Some(folder), Some(sum)) = (place.parent(), place.file_name().and_then(|name| name.to_str())) else {
        return false;
    };
    let half = beside(place, ".part");
    let Ok(mut file) = fs::create_dir_all(folder).and_then(|()| File::create(&half)) else { return false };
    let (mut hash, mut came, mut told) = (Sha256::new(), 0_u64, u32::MAX);
    let ended = web::stream_file(server, path, |bytes, all| {
        hash.update(bytes);
        came += bytes.len() as u64;
        if let Some(all) = all.filter(|&all| all > 0) {
            let now = (came as f32 / all as f32).min(1.0);
            // As many times as the ring has steps to show.
            let step = (now * 200.0) as u32;
            if step != told {
                told = step;
                part(now);
            }
        }
        file.write_all(bytes).is_ok() && !stop.load(Ordering::Relaxed)
    });
    let read: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    let whole = ended == Streamed::Whole && read.eq_ignore_ascii_case(sum) && file.flush().is_ok();
    drop(file);
    let there = whole && fs::rename(&half, place).is_ok();
    if there {
        let _ = fs::write(beside(place, ":Zone.Identifier"), FROM_THE_INTERNET);
    } else {
        let _ = fs::remove_file(&half);
        // Only if there is nothing else in it.
        let _ = fs::remove_dir(folder);
    }
    there
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::Mutex;

    use super::*;

    /// Answers one request of this PC's own with `body`, and says it is `long`.
    fn server(body: Vec<u8>, long: usize) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("its number").port();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let _ = stream.read(&mut [0; 2048]);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {long}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(&body);
        });
        Server::here(port)
    }

    /// A folder of the test's own, gone when it ends.
    struct Root(PathBuf);

    impl Root {
        fn new(name: &str) -> Self {
            Self(std::env::temp_dir().join(format!("mako-parcel-{name}-{}", std::process::id())))
        }

        fn place(&self, sum: &str) -> PathBuf {
            self.0.join("Maker.App.1.0").join(sum)
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sum(body: &[u8]) -> String {
        Sha256::digest(body).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn body() -> Vec<u8> {
        (0..600_000_u32).map(|at| (at % 251) as u8).collect()
    }

    #[test]
    fn the_file_is_left_where_winget_looks_for_it() {
        let root = Root::new("there");
        let body = body();
        let place = root.place(&sum(&body));
        let told = Mutex::new(Vec::new());
        let part = |part| told.lock().expect("alone").push(part);
        assert!(bring(&server(body.clone(), body.len()), "/app.exe", &place, &AtomicBool::new(false), part));
        assert_eq!(fs::read(&place).expect("it is there"), body);
        let mark = fs::read(beside(&place, ":Zone.Identifier")).expect("it is marked");
        assert_eq!(mark, FROM_THE_INTERNET);
        let told = told.into_inner().expect("alone");
        assert!(told.is_sorted() && told.last() == Some(&1.0), "{told:?}");
        assert!(bring(&Server::here(1), "/", &place, &AtomicBool::new(false), |_| ()), "it is not asked for twice");
    }

    #[test]
    fn nothing_is_left_of_a_file_that_is_another_or_was_stopped() {
        let root = Root::new("not");
        let body = body();
        let place = root.place(&sum(b"another"));
        assert!(!bring(&server(body.clone(), body.len()), "/", &place, &AtomicBool::new(false), |_| ()));
        assert!(!bring(&server(body.clone(), body.len()), "/", &place, &AtomicBool::new(true), |_| ()));
        assert!(!bring(&Server::here(1), "/", &place, &AtomicBool::new(false), |_| ()), "nobody answers");
        assert!(!place.parent().expect("its folder").exists());
        let place = root.place(&sum(&body));
        assert!(!bring(&server(body[..1000].to_vec(), body.len()), "/", &place, &AtomicBool::new(false), |_| ()), "cut short");
        assert!(!place.exists());
    }
}
