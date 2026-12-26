//! Reading out loud with the voices Windows has, which are on the computer: nothing of what is read
//! leaves it. A thread makes the sound of a piece at a time, the next while one is heard, and says
//! which word it is at. Held or over, it does nothing.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Media::Audio::{
    CALLBACK_NULL, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE, waveOutClose, waveOutGetPosition, waveOutOpen, waveOutPause,
    waveOutPrepareHeader, waveOutReset, waveOutRestart, waveOutUnprepareHeader, waveOutWrite,
};
use windows::Win32::Media::{MMTIME, TIME_BYTES, TIME_SAMPLES};
// The smaller of the two that Sonari is made with has what makes the voices: the other would be made
// again whole for them.
use windows_core_wv::{HSTRING, Interface};
use windows_wv::Media::Core::SpeechCue;
use windows_wv::Media::SpeechSynthesis::{SpeechAppendedSilence, SpeechSynthesizer, VoiceInformation};
use windows_wv::Storage::Streams::DataReader;

/// A piece goes to the end of a sentence once it is this long, in UTF-16 units, and no further than
/// the second: the longer one is, the longer its sound takes to be made.
const LONG: usize = 360;
const LONGEST: usize = 900;
/// The breath between two paragraphs.
const BREATH: Duration = Duration::from_millis(320);
/// Back goes to the start of the paragraph, and to the one before within this long of it.
const JUST_BEGAN: Duration = Duration::from_millis(1800);

/// A voice of Windows'.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Voice {
    pub id: String,
    pub name: String,
    /// What it speaks: `pt-BR`.
    pub lang: String,
}

/// The first part of a language: `pt` of `pt-BR`.
pub(super) fn tongue(lang: &str) -> &str {
    lang.split(['-', '_']).next().unwrap_or(lang)
}

/// The voice a text in `lang` is read with: the one chosen for it, else the one of the same country,
/// else any that speaks it. With the language not known, the first there is.
pub(super) fn voice_for<'a>(all: &'a [Voice], lang: Option<&str>, chosen: Option<&str>) -> Option<&'a Voice> {
    let Some(lang) = lang else {
        return all.iter().find(|voice| Some(voice.id.as_str()) == chosen).or(all.first());
    };
    let speaks = |voice: &&Voice| tongue(&voice.lang).eq_ignore_ascii_case(tongue(lang));
    all.iter()
        .filter(speaks)
        .find(|voice| Some(voice.id.as_str()) == chosen)
        .or_else(|| all.iter().find(|voice| voice.lang.eq_ignore_ascii_case(lang)))
        .or_else(|| all.iter().find(speaks))
}

/// The voices this Windows has, its own choice first.
pub(super) fn voices() -> Vec<Voice> {
    let read = |voice: &VoiceInformation| -> windows_core_wv::Result<Voice> {
        let name = voice.DisplayName()?.to_string();
        // Their maker says nothing of the voice.
        let name = name.strip_prefix("Microsoft ").map_or(name.clone(), str::to_string);
        Ok(Voice { id: voice.Id()?.to_string(), name, lang: voice.Language()?.to_string() })
    };
    let own = SpeechSynthesizer::DefaultVoice().ok().and_then(|voice| read(&voice).ok());
    let mut all: Vec<Voice> = SpeechSynthesizer::AllVoices().into_iter().flatten().filter_map(|voice| read(&voice).ok()).collect();
    all.sort_by_key(|voice| own.as_ref() != Some(voice));
    all
}

/// A stretch of a paragraph that is made at once.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Piece {
    block: usize,
    /// Where in the paragraph it begins, in UTF-16 units as pages count.
    from: u32,
    text: String,
}

/// The paragraphs in pieces, cut at the ends of sentences.
fn pieces(blocks: &[String]) -> Vec<Piece> {
    let mut all = Vec::new();
    for (block, text) in blocks.iter().enumerate() {
        let (mut begun, mut from, mut at, mut long, mut before) = (0, 0u32, 0u32, 0usize, ' ');
        for (index, ch) in text.char_indices() {
            let ends = ch.is_whitespace() && (matches!(before, '.' | '!' | '?' | '…' | ':' | ';') && long >= LONG || long >= LONGEST);
            let ends = ends || matches!(before, '。' | '！' | '？') && long >= LONG;
            if ends {
                all.push(Piece { block, from, text: text[begun..index].to_string() });
                (begun, from, long) = (index, at, 0);
            }
            at += ch.len_utf16() as u32;
            long += ch.len_utf16();
            before = ch;
        }
        all.push(Piece { block, from, text: text[begun..].to_string() });
    }
    all.retain(|piece| piece.text.chars().any(char::is_alphanumeric));
    all
}

/// Where `units` UTF-16 units into `text` are, in bytes, or where the letter there begins.
fn byte_at(text: &str, units: u32) -> usize {
    let mut at = 0;
    for (index, ch) in text.char_indices() {
        if at + ch.len_utf16() as u32 > units {
            return index;
        }
        at += ch.len_utf16() as u32;
    }
    text.len()
}

/// A word as it is said: from where to where in the text, and how far into the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Word {
    at: Duration,
    from: u32,
    to: u32,
}

/// A text made into sound.
#[derive(Clone, Debug, Default)]
struct Sound {
    rate: u32,
    channels: u16,
    pcm: Vec<i16>,
    words: Vec<Word>,
}

/// How long `samples` of `rate` in a second last. What a sound takes and what was heard of it are
/// both told by this: rounded in two ways, the last of it would never have been heard.
fn lasts(samples: u64, rate: u32) -> Duration {
    Duration::from_micros(samples * 1_000_000 / u64::from(rate.max(1)))
}

impl Sound {
    fn long(&self) -> Duration {
        lasts((self.pcm.len() / usize::from(self.channels.max(1))) as u64, self.rate)
    }

    /// `rest` of silence goes after it.
    fn rest(&mut self, rest: Duration) {
        let more = (rest.as_micros() as u64 * u64::from(self.rate) / 1_000_000) as usize;
        self.pcm.resize(self.pcm.len() + more * usize::from(self.channels), 0);
    }

    /// The word being said `at` so far into it.
    fn word_at(&self, at: Duration) -> Option<usize> {
        self.words.partition_point(|word| word.at <= at).checked_sub(1)
    }
}

/// The sound inside a WAV file of 16 bits.
fn from_wav(bytes: &[u8]) -> Option<(u32, u16, Vec<i16>)> {
    let two = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let four = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut kind) = (12, None);
    loop {
        let (name, long) = (bytes.get(at..at + 4)?, four(at + 4)? as usize);
        let begin = at + 8;
        match name {
            b"fmt " if two(begin)? == WAVE_FORMAT_PCM as u16 && two(begin + 14)? == 16 => kind = Some((four(begin + 4)?, two(begin + 2)?)),
            b"fmt " => return None,
            b"data" => {
                let (rate, channels) = kind?;
                let data = &bytes[begin..begin.saturating_add(long).min(bytes.len())];
                return Some((rate, channels, data.as_chunks().0.iter().map(|two| i16::from_le_bytes(*two)).collect()));
            }
            _ => {}
        }
        at = begin.checked_add(long)? + (long & 1);
    }
}

/// Makes the sound of `text`, said by the voice `id` at `speed` hundredths of its own.
fn make(text: &str, id: &str, speed: u16) -> Option<Sound> {
    let made = || -> windows_core_wv::Result<(Vec<u8>, Vec<Word>)> {
        let maker = SpeechSynthesizer::new()?;
        if let Some(voice) = SpeechSynthesizer::AllVoices()?.into_iter().find(|voice| voice.Id().is_ok_and(|own| own == *id)) {
            maker.SetVoice(&voice)?;
        }
        let options = maker.Options()?;
        options.SetSpeakingRate(f64::from(speed) / 100.0)?;
        options.SetIncludeWordBoundaryMetadata(true)?;
        // The breath after a paragraph is given here, and a piece may end in the middle of one.
        let _ = options.SetAppendedSilence(SpeechAppendedSilence::Min);
        let stream = maker.SynthesizeTextToStreamAsync(&HSTRING::from(text))?.join()?;
        let mut words = Vec::new();
        for track in stream.TimedMetadataTracks()? {
            for cue in track.Cues()? {
                let Ok(cue) = cue.cast::<SpeechCue>() else {
                    continue;
                };
                let at = Duration::from_nanos(u64::try_from(cue.StartTime()?.Duration).unwrap_or(0) * 100);
                let place = |found: windows_core_wv::Result<windows_wv::Foundation::IReference<i32>>| found?.Value();
                if let (Ok(from), Ok(last)) = (place(cue.StartPositionInInput()), place(cue.EndPositionInInput())) {
                    let from = u32::try_from(from).unwrap_or(0);
                    words.push(Word { at, from, to: u32::try_from(last).unwrap_or(0).max(from) + 1 });
                }
            }
        }
        let size = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut bytes = vec![0; size as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok((bytes, words))
    };
    let (bytes, mut words) = made().ok()?;
    let (rate, channels, pcm) = from_wav(&bytes)?;
    words.sort_by_key(|word| word.at);
    Some(Sound { rate, channels, pcm, words })
}

/// Where the sound goes: the place Windows plays to, kept open from a piece to the next.
struct Out {
    to: HWAVEOUT,
    rate: u32,
    channels: u16,
    /// What is being heard; its place cannot change before it is given back.
    now: Option<(Box<WAVEHDR>, Vec<i16>)>,
}

impl Out {
    fn open(rate: u32, channels: u16) -> Option<Self> {
        let block = channels * 2;
        let kind = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: channels,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * u32::from(block),
            nBlockAlign: block,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut to = HWAVEOUT::default();
        // SAFETY: Both are this call's own; nothing is called back.
        let opened = unsafe { waveOutOpen(Some(&mut to), WAVE_MAPPER, &kind, None, None, CALLBACK_NULL) };
        (opened == 0).then_some(Self { to, rate, channels, now: None })
    }

    fn stop(&mut self) {
        // SAFETY: It is open until dropped; the reset gives the sound back before it goes.
        unsafe {
            let _ = waveOutReset(self.to);
            if let Some((mut head, _)) = self.now.take() {
                let _ = waveOutUnprepareHeader(self.to, &mut *head, size_of::<WAVEHDR>() as u32);
            }
        }
    }

    /// Plays `pcm` from its start, or has it ready when `held`. False when Windows does not take it.
    fn play(&mut self, mut pcm: Vec<i16>, held: bool) -> bool {
        self.stop();
        let head = WAVEHDR { lpData: windows::core::PSTR(pcm.as_mut_ptr().cast()), dwBufferLength: (pcm.len() * 2) as u32, ..Default::default() };
        let mut head = Box::new(head);
        self.hold(held);
        // SAFETY: The head and the sound stay where they are, in `now`, until `stop` takes them back.
        let taken = unsafe {
            waveOutPrepareHeader(self.to, &mut *head, size_of::<WAVEHDR>() as u32) == 0 && waveOutWrite(self.to, &mut *head, size_of::<WAVEHDR>() as u32) == 0
        };
        self.now = Some((head, pcm));
        taken
    }

    fn hold(&self, on: bool) {
        // SAFETY: It is open until dropped.
        let _ = unsafe { if on { waveOutPause(self.to) } else { waveOutRestart(self.to) } };
    }

    /// How much of the sound was heard.
    fn heard(&self) -> Duration {
        let mut time = MMTIME { wType: TIME_SAMPLES, ..Default::default() };
        // SAFETY: It is open until dropped, and what it writes is this call's own.
        let told = unsafe { waveOutGetPosition(self.to, &mut time, size_of::<MMTIME>() as u32) };
        // SAFETY: Both kinds are the same number of 32 bits, whichever of them it answered with.
        let count = unsafe { time.u.sample };
        let samples = match time.wType {
            _ if told != 0 => 0,
            TIME_SAMPLES => count,
            TIME_BYTES => count / u32::from(self.channels * 2),
            _ => 0,
        };
        lasts(u64::from(samples), self.rate)
    }

    /// Whether Windows is done with what it was given.
    fn done(&self) -> bool {
        // SAFETY: The head is where it was put until `stop`; Windows writes this one number in it.
        self.now.as_ref().is_some_and(|(head, _)| unsafe { std::ptr::read_volatile(&raw const head.dwFlags) } & WHDR_DONE != 0)
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: Nothing plays in it any more, and it is not used again.
        let _ = unsafe { waveOutClose(self.to) };
    }
}

/// What is asked of who reads.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ask {
    Hold(bool),
    /// The paragraph after, or the start of this one or of the one before.
    Skip(bool),
    Speed(u16),
    Voice(String),
    /// These paragraphs say something else now.
    Text(Vec<(usize, String)>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum State {
    /// The first sound is being made.
    #[default]
    Coming,
    Speaking,
    Held,
    /// It reached the end.
    Over,
    /// There is no voice, or nothing to hear it with.
    Failed,
}

/// Where the reading is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Now {
    pub state: State,
    /// The paragraph, and the word in it from where to where.
    pub block: usize,
    pub word: (u32, u32),
}

/// One is heard at a time, in all of Sonari's windows: the number of the last that began.
static TURN: AtomicU64 = AtomicU64::new(0);

/// Someone reading a text out loud, until it is dropped.
pub(super) struct Speaker {
    asks: Option<Sender<Ask>>,
    now: Arc<Mutex<Now>>,
    thread: Option<JoinHandle<()>>,
}

/// How a text is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Manner {
    pub voice: String,
    /// In hundredths of the voice's own.
    pub speed: u16,
    /// It goes on without being heard, as the pages do where the engine is told so.
    pub silent: bool,
}

impl Speaker {
    /// Reads `blocks` from the paragraph `first` on. `wake` is called at each word, and when it stops.
    pub(super) fn new(blocks: &[String], first: usize, manner: Manner, wake: impl Fn() + Send + 'static) -> Self {
        let all = pieces(blocks);
        let (asks, asked) = mpsc::channel();
        let now = Arc::new(Mutex::new(Now { block: first, ..Now::default() }));
        let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
        let told = now.clone();
        let tell = move |new: Now| {
            let mut now = told.lock().unwrap_or_else(|held| held.into_inner());
            if std::mem::replace(&mut *now, new) != new {
                drop(now);
                wake();
            }
        };
        let work = move || Reading { all, manner, turn, held: false, out: None }.read(first, &asked, &tell);
        let thread = std::thread::Builder::new().name("sonari-voice".into()).spawn(work).ok();
        Self { asks: Some(asks), now, thread }
    }

    pub(super) fn now(&self) -> Now {
        *self.now.lock().unwrap_or_else(|held| held.into_inner())
    }

    fn ask(&self, what: Ask) {
        if let Some(asks) = &self.asks {
            let _ = asks.send(what);
        }
    }

    pub(super) fn hold(&self, on: bool) {
        self.ask(Ask::Hold(on));
    }

    pub(super) fn skip(&self, forward: bool) {
        self.ask(Ask::Skip(forward));
    }

    pub(super) fn speed(&self, speed: u16) {
        self.ask(Ask::Speed(speed));
    }

    pub(super) fn voice(&self, id: &str) {
        self.ask(Ask::Voice(id.to_string()));
    }

    pub(super) fn changed(&self, blocks: Vec<(usize, String)>) {
        self.ask(Ask::Text(blocks));
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        // With no one to ask any more, it stops at once; a sound being made is let end by itself.
        self.asks = None;
        drop(self.thread.take());
    }
}

/// Why a piece is not heard to its end.
enum Left {
    /// It was.
    Heard,
    /// Goes on from here: the piece, and how far into its paragraph.
    To(usize, u32),
    /// No one listens any more.
    Gone,
}

struct Reading {
    all: Vec<Piece>,
    manner: Manner,
    turn: u64,
    held: bool,
    out: Option<Out>,
}

impl Reading {
    fn read(mut self, first: usize, asked: &Receiver<Ask>, tell: &dyn Fn(Now)) {
        let mut at = self.all.partition_point(|piece| piece.block < first);
        let mut from = 0;
        let mut next: Option<(String, Manner, JoinHandle<Option<Sound>>)> = None;
        while let Some(piece) = self.all.get(at).cloned() {
            // The rest of a paragraph, when it goes on from the middle of it.
            let skipped = byte_at(&piece.text, from.max(piece.from) - piece.from);
            let begun = piece.from + piece.text[..skipped].encode_utf16().count() as u32;
            let ready = next.take().filter(|(text, manner, _)| skipped == 0 && *text == piece.text && *manner == self.manner);
            let sound = match ready {
                Some((_, _, making)) => making.join().ok().flatten(),
                None => make(&piece.text[skipped..], &self.manner.voice, self.manner.speed),
            };
            let Some(sound) = sound else {
                return tell(Now { state: State::Failed, block: piece.block, word: (0, 0) });
            };
            if let Some(after) = self.all.get(at + 1).map(|piece| piece.text.clone()) {
                let (text, manner) = (after.clone(), self.manner.clone());
                let making = std::thread::spawn(move || make(&text, &manner.voice, manner.speed));
                next = Some((after, self.manner.clone(), making));
            }
            match self.hear(sound, at, begun, asked, tell) {
                Left::Heard => (at, from) = (at + 1, 0),
                Left::To(piece, place) => (at, from) = (piece, place),
                Left::Gone => return,
            }
        }
        tell(Now { state: State::Over, ..Now::default() });
    }

    /// Plays `sound`, of the piece `at` from `begun` on, and tells of each word.
    fn hear(&mut self, mut sound: Sound, at: usize, begun: u32, asked: &Receiver<Ask>, tell: &dyn Fn(Now)) -> Left {
        let block = self.all[at].block;
        if self.manner.silent {
            sound.pcm.fill(0);
        }
        // The breath is only between paragraphs.
        if self.all.get(at + 1).is_some_and(|next| next.block != block) {
            sound.rest(BREATH);
        }
        let end = sound.long();
        if self.out.as_ref().is_none_or(|out| (out.rate, out.channels) != (sound.rate, sound.channels)) {
            self.out = Out::open(sound.rate, sound.channels);
        }
        // What was asked while the sound was being made comes before any of it is heard.
        let mut waiting = match asked.try_recv() {
            Err(TryRecvError::Disconnected) => return Left::Gone,
            told => told.ok(),
        };
        let pcm = std::mem::take(&mut sound.pcm);
        if !self.out.as_mut().is_some_and(|out| out.play(pcm, self.held)) {
            tell(Now { state: State::Failed, block, word: (0, 0) });
            return Left::Gone;
        }
        let mut word = (begun, begun);
        loop {
            let heard = self.out.as_ref().map_or(end, Out::heard);
            let said = sound.word_at(heard);
            if let Some(said) = said.and_then(|n| sound.words.get(n)) {
                word = (begun + said.from, begun + said.to);
            }
            tell(Now { state: if self.held { State::Held } else { State::Speaking }, block, word });
            if heard >= end || self.out.as_ref().is_some_and(Out::done) {
                return Left::Heard;
            }
            let until = sound.words.get(said.map_or(0, |n| n + 1)).map_or(end, |word| word.at.min(end));
            let ask = if let Some(ask) = waiting.take() {
                Ok(ask)
            } else if self.held {
                asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                // Windows counts what was heard in steps: a little later is always past the word's start.
                asked.recv_timeout(until.saturating_sub(heard) + Duration::from_millis(4))
            };
            // Another began: this one is held, until it is the one asked to go on.
            if ask == Ok(Ask::Hold(false)) {
                self.turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
            } else if !self.held && TURN.load(Ordering::Relaxed) != self.turn {
                self.held = true;
                if let Some(out) = &self.out {
                    out.hold(true);
                }
            }
            match ask {
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Left::Gone,
                Ok(Ask::Hold(on)) => {
                    self.held = on;
                    if let Some(out) = &self.out {
                        out.hold(on);
                    }
                }
                Ok(Ask::Skip(forward)) => {
                    // After the last paragraph there is nothing: that is the end.
                    return Left::To(self.skips(at, forward, heard), 0);
                }
                Ok(Ask::Speed(speed)) => {
                    self.manner.speed = speed;
                    return Left::To(at, word.0);
                }
                Ok(Ask::Voice(id)) => {
                    self.manner.voice = id;
                    return Left::To(at, word.0);
                }
                Ok(Ask::Text(blocks)) => self.turn_into(at, blocks),
            }
        }
    }

    /// The paragraphs after the one of the piece `at` that say something else now.
    fn turn_into(&mut self, at: usize, blocks: Vec<(usize, String)>) {
        let now = self.all[at].block;
        for (block, text) in blocks.into_iter().filter(|(block, _)| *block > now) {
            let begin = self.all.partition_point(|piece| piece.block < block);
            let end = self.all.partition_point(|piece| piece.block <= block);
            let new = pieces(&[text]).into_iter().map(|piece| Piece { block, ..piece });
            self.all.splice(begin..end, new);
        }
    }

    /// The piece that is gone to from the piece `at`, `heard` so far into it.
    fn skips(&self, at: usize, forward: bool, heard: Duration) -> usize {
        let block = self.all[at].block;
        let first = |of: usize| self.all.partition_point(|piece| piece.block < of);
        if forward {
            return first(block + 1);
        }
        let begin = first(block);
        if at > begin || heard > JUST_BEGAN || begin == 0 { begin } else { first(self.all[begin - 1].block) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(name: &str, lang: &str) -> Voice {
        Voice { id: name.to_lowercase(), name: name.into(), lang: lang.into() }
    }

    #[test]
    fn a_text_is_read_by_who_speaks_it() {
        let all = [voice("Maria", "pt-BR"), voice("Daniel", "pt-BR"), voice("Helia", "pt-PT"), voice("Zira", "en-US")];
        let of = |lang: Option<&str>, chosen: Option<&str>| voice_for(&all, lang, chosen).map(|voice| voice.name.as_str());
        assert_eq!(of(Some("pt"), None), Some("Maria"));
        assert_eq!(of(Some("pt-PT"), None), Some("Helia"));
        assert_eq!(of(Some("pt-BR"), Some("daniel")), Some("Daniel"));
        assert_eq!(of(Some("en"), Some("daniel")), Some("Zira"), "who was chosen does not speak it");
        assert_eq!(of(Some("de"), None), None, "no one reads what they do not speak");
        assert_eq!((of(None, None), of(None, Some("zira"))), (Some("Maria"), Some("Zira")));
    }

    #[test]
    fn paragraphs_are_cut_at_the_ends_of_sentences() {
        let long = "Uma frase com acentuação e um emoji 😀 no meio. ".repeat(20);
        let all = pieces(&["Título".into(), " \u{a0}—".into(), long.clone()]);
        assert_eq!(all[0], Piece { block: 0, from: 0, text: "Título".into() });
        assert!(all[1..].iter().all(|piece| piece.block == 2), "what has no words is not read");
        assert!(all.len() > 2);
        assert_eq!(all[1..].iter().map(|piece| piece.text.as_str()).collect::<String>().trim_end(), long.trim_end());
        let mut from = 0;
        for piece in &all[1..] {
            assert_eq!(piece.from, from);
            assert!(piece.text.trim_end().ends_with('.'));
            from += piece.text.encode_utf16().count() as u32;
            assert_eq!(&long[byte_at(&long, piece.from)..][..piece.text.len()], piece.text);
        }
        let endless = "palavra ".repeat(400);
        assert!(pieces(&[endless]).iter().all(|piece| piece.text.len() <= LONGEST + 8));
    }

    #[test]
    fn the_sound_is_found_in_its_file_and_the_word_in_the_sound() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        wav.extend(16_000u32.to_le_bytes());
        wav.extend(32_000u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"LIST\x03\0\0\0abc\0data\x04\0\0\0\x01\0\xff\xff");
        assert_eq!(from_wav(&wav), Some((16_000, 1, vec![1, -1])));
        assert_eq!(from_wav(b"RIFF\0\0\0\0WAVEdata\xff\xff\xff\xff"), None);
        let word = |at, from| Word { at: Duration::from_millis(at), from, to: from + 3 };
        let sound = Sound { rate: 16_000, channels: 1, pcm: vec![0; 32_000], words: vec![word(50, 0), word(400, 4)] };
        assert_eq!(sound.long(), Duration::from_secs(2));
        let at = |ms| sound.word_at(Duration::from_millis(ms));
        assert_eq!((at(0), at(50), at(399), at(1900)), (None, Some(0), Some(0), Some(1)));
    }

    /// With an odd number of samples the end was half a one after the last: it was waited for for ever.
    #[test]
    fn a_sound_is_over_once_all_of_it_was_heard() {
        for (rate, channels) in [(16_000, 1), (22_050, 1), (24_000, 2), (44_100, 2)] {
            for samples in 7_997..8_003usize {
                let mut sound = Sound { rate, channels, pcm: vec![1; samples * usize::from(channels)], words: Vec::new() };
                for rest in [Duration::ZERO, BREATH] {
                    sound.rest(rest);
                    let given = sound.pcm.len() as u64 / u64::from(channels);
                    assert!(lasts(given, rate) >= sound.long(), "{samples} at {rate}, {rest:?} after");
                    assert!(lasts(given - 1, rate) < sound.long());
                }
                assert!(sound.long() >= lasts(samples as u64, rate) + BREATH - Duration::from_micros(100));
            }
        }
    }

    #[test]
    fn back_goes_to_the_start_of_the_paragraph_first() {
        let piece = |block, from| Piece { block, from, text: "a".into() };
        let all = vec![piece(0, 0), piece(2, 0), piece(2, 400), piece(5, 0)];
        let manner = Manner { voice: String::new(), speed: 100, silent: true };
        let reading = Reading { all, manner, turn: 0, held: false, out: None };
        let (soon, late) = (Duration::from_millis(200), Duration::from_secs(4));
        assert_eq!(reading.skips(1, true, soon), 3);
        assert_eq!(reading.skips(3, true, soon), 4, "past the last it is over");
        assert_eq!(reading.skips(2, false, soon), 1, "the paragraph began in the piece before");
        assert_eq!((reading.skips(3, false, late), reading.skips(3, false, soon)), (3, 1));
        assert_eq!(reading.skips(0, false, soon), 0);
    }

    #[test]
    fn what_comes_later_may_say_something_else_by_then() {
        let manner = Manner { voice: String::new(), speed: 100, silent: true };
        let all = pieces(&["One".into(), "Two".into(), "Three".into(), "Four".into()]);
        let mut reading = Reading { all, manner, turn: 0, held: false, out: None };
        reading.turn_into(1, vec![(1, "Dois".into()), (2, "Uma frase. ".repeat(60)), (3, "Quatro".into())]);
        let of = |block| reading.all.iter().filter(move |piece| piece.block == block).map(|piece| piece.text.as_str()).collect::<Vec<_>>();
        assert_eq!((of(0), of(1), of(3)), (vec!["One"], vec!["Two"], vec!["Quatro"]), "the one being heard stays");
        assert_eq!(of(2).len(), 2);
        assert!(reading.all.is_sorted_by_key(|piece| (piece.block, piece.from)));
    }

    /// With the voices of this Windows and nothing heard: `cargo test ... voices_of_this_windows -- --ignored --nocapture`.
    #[test]
    #[ignore = "asks the voices of this Windows"]
    fn voices_of_this_windows() {
        let all = voices();
        println!("{all:?}");
        let text = "Olá, mundo! Esta é a segunda frase, com vírgula.";
        for speed in [100, 200] {
            let began = std::time::Instant::now();
            let sound = make(text, &all[0].id, speed).expect("a sound");
            println!("{speed}: made in {:?}, {:?} long, {} Hz", began.elapsed(), sound.long(), sound.rate);
            let said: Vec<String> = sound.words.iter().map(|w| format!("{}@{}", &text[byte_at(text, w.from)..byte_at(text, w.to)], w.at.as_millis())).collect();
            println!("{said:?}");
            assert!(said[0].starts_with("Olá") && said.len() >= 8);
        }
    }
}
