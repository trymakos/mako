//! One small text from the internet, over HTTPS alone. Waits for it: never on a thread that draws.

use std::ffi::c_void;
use std::time::Duration;

use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_DISABLE_COOKIES, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_DECOMPRESSION,
    WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_RETRY_AFTER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts,
};
use windows::core::{HSTRING, PCWSTR, w};

/// What programs say they are. No name, no version of Windows, nothing of the user's.
const AGENT: PCWSTR = w!("lyrics-client/1.0");
/// The way of packing that Windows undoes by itself (`winhttp.h` has the name, not its crate).
const WINHTTP_DECOMPRESSION_FLAG_GZIP: u32 = 1;
/// More than that is not what was asked for.
const MOST: usize = 4 << 20;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Text(String),
    /// The server has no such thing, or cannot say.
    Nothing,
    /// It is not to be asked again before then.
    Later(Duration),
    /// No connection, or it broke.
    Unreachable,
}

struct Handle(*mut c_void);

impl Handle {
    fn of(handle: *mut c_void) -> Option<Self> {
        (!handle.is_null()).then_some(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Opened with it.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub(crate) fn get(host: &str, path: &str) -> Answer {
    text_of(ask(host, path, MOST))
}

fn text_of(answer: Option<Raw>) -> Answer {
    answer.map_or(Answer::Unreachable, |answer| match answer {
        Raw::Body(bytes) => String::from_utf8(bytes).map_or(Answer::Nothing, Answer::Text),
        Raw::Nothing => Answer::Nothing,
        Raw::Later(wait) => Answer::Later(wait),
    })
}

/// A way to servers that stays open between questions, for those that follow one another: only the
/// first waits for the greetings of a connection. It keeps no cookies, so nothing ties one question
/// to the next, and gives up soon: an answer that comes late is of no use.
pub(crate) struct Kept(Handle);

// SAFETY: WinHTTP takes a session from any thread, and from many at once.
unsafe impl Send for Kept {}
// SAFETY: As above.
unsafe impl Sync for Kept {}

impl Kept {
    pub(crate) fn new() -> Option<Self> {
        session([3000; 4]).map(Self)
    }

    /// As [`get`].
    pub(crate) fn get(&self, server: &Server, path: &str) -> Answer {
        text_of(body_of(MOST, |taken| request_in(&self.0, true, server, path, taken)))
    }
}

/// A whole file over HTTPS, following redirects, when it is no larger than `most` bytes. Waits
/// for it, as [`get`] does.
pub(crate) fn download(host: &str, path: &str, most: usize) -> Option<Vec<u8>> {
    match ask(host, path, most)? {
        Raw::Body(bytes) => Some(bytes),
        _ => None,
    }
}

/// Who is asked: over HTTPS, but for a server of this PC's own that a test has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Server {
    host: String,
    port: u16,
    secure: bool,
}

impl Server {
    pub(crate) fn https(host: &str) -> Self {
        Self { host: host.to_string(), port: INTERNET_DEFAULT_HTTPS_PORT, secure: true }
    }

    pub(crate) fn here(port: u16) -> Self {
        Self { host: "127.0.0.1".to_string(), port, secure: false }
    }
}

/// Reads what is at `path`, as [`get`] does, and gives it to `part` as it comes, until that says to
/// stop. For a file too large to have in memory.
pub(crate) fn stream(server: &Server, path: &str, mut part: impl FnMut(&[u8]) -> bool) -> Streamed {
    let mut stopped = false;
    let asked = request(server, path, |bytes| {
        stopped = !part(bytes);
        !stopped
    });
    match asked {
        Some(Asked::Read) if stopped => Streamed::Stopped,
        Some(Asked::Read) => Streamed::Whole,
        Some(_) => Streamed::Nothing,
        None => Streamed::Unreachable,
    }
}

/// How [`stream`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Streamed {
    Whole,
    Stopped,
    Nothing,
    Unreachable,
}

enum Raw {
    Body(Vec<u8>),
    Nothing,
    Later(Duration),
}

fn ask(host: &str, path: &str, most: usize) -> Option<Raw> {
    body_of(most, |taken| request(&Server::https(host), path, taken))
}

/// The whole of what `asks` gives, if it is not more than `most`.
fn body_of(most: usize, asks: impl FnOnce(&mut dyn FnMut(&[u8]) -> bool) -> Option<Asked>) -> Option<Raw> {
    let mut body = Vec::new();
    let asked = asks(&mut |bytes| {
        body.extend_from_slice(bytes);
        body.len() <= most
    })?;
    Some(match asked {
        Asked::Read if body.len() > most => Raw::Nothing,
        Asked::Read => Raw::Body(body),
        Asked::Nothing => Raw::Nothing,
        Asked::Later(wait) => Raw::Later(wait),
    })
}

enum Asked {
    /// All of it, or as much as was wanted.
    Read,
    Nothing,
    Later(Duration),
}

/// Opened to ask, and to give up each step (to find the server, to reach it, to ask it and to hear
/// from it) after so many milliseconds.
fn session([find, reach, ask, hear]: [i32; 4]) -> Option<Handle> {
    // SAFETY: The session is closed with its `Handle`, and what is told of it is copied.
    unsafe {
        let proxy = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle::of(WinHttpOpen(AGENT, proxy, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, find, reach, ask, hear).ok()?;
        // Packed it is a tenth of the size; without, it only takes longer.
        // Not `deflate`: some servers put it in the wrapping its name was meant for, which WinHTTP
        // does not read, and the answer is lost.
        let packed = WINHTTP_DECOMPRESSION_FLAG_GZIP.to_ne_bytes();
        let _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_DECOMPRESSION, Some(&packed));
        Some(session)
    }
}

fn request(server: &Server, path: &str, mut taken: impl FnMut(&[u8]) -> bool) -> Option<Asked> {
    request_in(&session([5000, 5000, 5000, 12000])?, false, server, path, &mut taken)
}

/// Asks through `session`; `alone`: with no cookies.
fn request_in(session: &Handle, alone: bool, server: &Server, path: &str, taken: &mut dyn FnMut(&[u8]) -> bool) -> Option<Asked> {
    // SAFETY: Each handle is closed with its `Handle`, the last opened first; the buffers outlive
    // the calls that fill them.
    unsafe {
        let connection = Handle::of(WinHttpConnect(session.0, &HSTRING::from(&server.host), server.port, 0))?;
        let secure = if server.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = Handle::of(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            secure,
        ))?;
        if alone {
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&WINHTTP_DISABLE_COOKIES.to_ne_bytes())).ok()?;
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        let number = |what: u32| {
            let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
            let into = Some((&raw mut value).cast());
            let what = what | WINHTTP_QUERY_FLAG_NUMBER;
            WinHttpQueryHeaders(request.0, what, PCWSTR::null(), into, &mut size, std::ptr::null_mut())
                .ok()
                .map(|()| value)
        };
        match number(WINHTTP_QUERY_STATUS_CODE)? {
            200 => {}
            429 | 503 => {
                let seconds = number(WINHTTP_QUERY_RETRY_AFTER).unwrap_or(60).clamp(1, 3600);
                // And a little more, so that not everybody is back at once.
                return Some(Asked::Later(Duration::from_secs(u64::from(seconds) * 13 / 10 + 1)));
            }
            _ => return Some(Asked::Nothing),
        }
        let mut part = vec![0u8; 32 << 10];
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut read).ok()?;
            if read == 0 {
                break;
            }
            if !taken(&part[..read as usize]) {
                break;
            }
        }
        Some(Asked::Read)
    }
}

/// `text` as it can be after the `=` of an address.
pub(crate) fn escaped(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is typed is asked about letter by letter: a connection for each would answer to none
    /// in time.
    #[test]
    fn what_is_kept_asks_again_on_the_same_connection_and_brings_no_cookies() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server::here(listener.local_addr().unwrap().port());
        let there = std::thread::spawn(move || {
            let (mut line, _) = listener.accept().unwrap();
            let mut asked = Vec::new();
            for said in ["one", "two"] {
                let mut heard = Vec::new();
                while !heard.ends_with(b"\r\n\r\n") {
                    let mut byte = [0u8; 1];
                    line.read_exact(&mut byte).unwrap();
                    heard.push(byte[0]);
                }
                asked.push(String::from_utf8(heard).unwrap());
                write!(line, "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nSet-Cookie: who=me; Path=/\r\n\r\n{said}").unwrap();
            }
            asked
        });
        let kept = Kept::new().unwrap();
        // The second is only heard on the connection of the first: the server takes no other.
        assert_eq!(kept.get(&server, "/a"), Answer::Text("one".into()));
        assert_eq!(kept.get(&server, "/b"), Answer::Text("two".into()));
        let asked = there.join().unwrap();
        assert!(asked[1].starts_with("GET /b ") && !asked[1].to_lowercase().contains("cookie"), "{}", asked[1]);
    }

    #[test]
    fn nothing_of_a_name_ends_the_address_it_is_in() {
        assert_eq!(escaped("Name 2"), "Name%202");
        assert_eq!(escaped("a&b=c?#/%"), "a%26b%3Dc%3F%23%2F%25");
        assert_eq!(escaped("ção"), "%C3%A7%C3%A3o");
    }

    #[test]
    fn a_server_that_is_not_there_is_told_of() {
        assert_eq!(get("nowhere.invalid", "/"), Answer::Unreachable);
    }
}
