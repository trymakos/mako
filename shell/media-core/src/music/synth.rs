//! Sixteen channels of instruments, playing together.

use super::bank::{Bank, Envelope, Region, seconds};
use super::notes::Event;

/// How often what moves in a note is worked out, in frames.
const STEP: usize = 64;
/// How many notes sound at once. One more takes the place of the faintest.
const VOICES: usize = 96;
/// What is left of it cannot be heard, in decibels.
const SILENCE: f32 = -96.0;
/// As loud as recorded music, and most songs stay under the loudest a sample can be.
const MASTER: f32 = 0.9;
const DRUMS: usize = 9;

#[derive(Debug, Clone, Copy)]
struct Channel {
    bank: u8,
    program: u8,
    instrument: usize,
    volume: u8,
    expression: u8,
    pan: u8,
    wheel: u8,
    pedal: bool,
    /// In hundredths of half a tone.
    bend: f32,
    bend_by: f32,
    tuned: f32,
    asked: (u8, u8),
}

impl Channel {
    const fn new() -> Self {
        Self {
            bank: 0,
            program: 0,
            instrument: 0,
            volume: 100,
            expression: 127,
            pan: 64,
            wheel: 0,
            pedal: false,
            bend: 0.0,
            bend_by: 200.0,
            tuned: 0.0,
            asked: (127, 127),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Attack,
    Decay,
    Release,
    Over,
}

/// A loudness or a pitch that rises when the key is struck, falls to where it stays, and to
/// nothing once the key is let go.
#[derive(Debug, Clone, Copy)]
struct Course {
    stage: Stage,
    /// 0 to 1.
    level: f32,
    /// Per second.
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

impl Course {
    fn new(envelope: &Envelope, blow: f32, key: f32) -> Self {
        let speed = |cents: f32| 1.0 / seconds(cents).max(0.001);
        Self {
            stage: Stage::Attack,
            level: 0.0,
            attack: speed(envelope.attack + envelope.attack_by_blow * blow),
            decay: speed(envelope.decay + envelope.decay_by_key * key),
            sustain: envelope.sustain,
            // Shorter clicks.
            release: speed(envelope.release).min(200.0),
        }
    }

    fn step(&mut self, dt: f32) {
        match self.stage {
            Stage::Attack => {
                self.level += self.attack * dt;
                if self.level >= 1.0 {
                    (self.level, self.stage) = (1.0, Stage::Decay);
                }
            }
            Stage::Decay => self.level = (self.level - self.decay * dt).max(self.sustain),
            Stage::Release => {
                self.level -= self.release * dt;
                if self.level <= 0.0 {
                    (self.level, self.stage) = (0.0, Stage::Over);
                }
            }
            Stage::Over => {}
        }
    }
}

#[derive(Debug, Clone)]
struct Voice {
    channel: usize,
    key: u8,
    region: Region,
    /// The key was let go, and only the pedal holds it.
    held: bool,
    loud: Course,
    pitch: Course,
    /// What the blow and the recording make of it.
    gain: f32,
    /// Where it is in the recording, in samples.
    at: f64,
    /// Seconds since it was struck.
    age: f32,
    /// How loud it was on each side when last worked out.
    was: (f32, f32),
}

impl Voice {
    fn let_go(&mut self) {
        if self.loud.stage == Stage::Attack {
            // The rise is even in strength, and the fall in decibels.
            self.loud.level = 1.0 + decibels(self.loud.level) / -SILENCE;
        }
        for course in [&mut self.loud, &mut self.pitch] {
            if course.stage != Stage::Over {
                course.stage = Stage::Release;
            }
        }
        self.held = false;
    }

    fn cut(&mut self) {
        self.let_go();
        self.loud.release = 200.0;
    }

    fn strength(&self) -> f32 {
        match self.loud.stage {
            Stage::Attack => self.loud.level,
            Stage::Over => 0.0,
            _ => amplitude((self.loud.level - 1.0) * -SILENCE),
        }
    }
}

fn amplitude(decibels: f32) -> f32 {
    10f32.powf(decibels / 20.0)
}

fn decibels(amplitude: f32) -> f32 {
    20.0 * amplitude.max(1e-5).log10()
}

#[derive(Debug)]
pub(super) struct Synth {
    bank: Bank,
    rate: f32,
    channels: [Channel; 16],
    voices: Vec<Voice>,
}

impl Synth {
    pub(super) fn new(bank: Bank, rate: u32) -> Self {
        let mut synth = Self {
            bank,
            rate: rate as f32,
            channels: [Channel::new(); 16],
            voices: Vec::with_capacity(VOICES),
        };
        synth.reset();
        synth
    }

    pub(super) fn reset(&mut self) {
        self.voices.clear();
        self.channels = [Channel::new(); 16];
        for channel in 0..16 {
            self.choose(channel);
        }
    }

    fn choose(&mut self, channel: usize) {
        let c = &mut self.channels[channel];
        c.instrument = self.bank.instrument(
            channel == DRUMS,
            u32::from(c.bank) << 8,
            u32::from(c.program),
        );
    }

    pub(super) fn hear(&mut self, event: Event) {
        let channel = usize::from(event.status & 15);
        let (a, b) = (event.a, event.b);
        match event.status & 0xF0 {
            0x90 if b > 0 => self.strike(channel, a, b),
            0x80 | 0x90 => {
                let pedal = self.channels[channel].pedal;
                for voice in &mut self.voices {
                    if voice.channel == channel
                        && voice.key == a
                        && voice.loud.stage != Stage::Release
                    {
                        if pedal {
                            voice.held = true;
                        } else {
                            voice.let_go();
                        }
                    }
                }
            }
            0xB0 => self.control(channel, a, b),
            0xC0 => {
                self.channels[channel].program = a;
                self.choose(channel);
            }
            0xE0 => {
                let to = f32::from(i16::from(b) << 7 | i16::from(a)) - 8_192.0;
                self.channels[channel].bend = to / 8_192.0;
            }
            _ => {}
        }
    }

    fn control(&mut self, channel: usize, what: u8, to: u8) {
        let c = &mut self.channels[channel];
        match what {
            0 => c.bank = to,
            1 => c.wheel = to,
            6 => match c.asked {
                (0, 0) => c.bend_by = f32::from(to) * 100.0,
                (0, 1) => c.tuned = (f32::from(to) - 64.0) / 64.0 * 100.0,
                (0, 2) => c.tuned = (f32::from(to) - 64.0) * 100.0,
                _ => {}
            },
            7 => c.volume = to,
            10 => c.pan = to,
            11 => c.expression = to,
            64 => {
                c.pedal = to >= 64;
                if !c.pedal {
                    self.voices
                        .iter_mut()
                        .filter(|v| v.channel == channel && v.held)
                        .for_each(Voice::let_go);
                }
            }
            98 | 99 => c.asked = (127, 127),
            100 => c.asked.1 = to,
            101 => c.asked.0 = to,
            120 => {
                let mine = self.voices.iter_mut().filter(|v| v.channel == channel);
                mine.for_each(Voice::cut);
            }
            121 => {
                (c.wheel, c.expression, c.pedal, c.bend) = (0, 127, false, 0.0);
                c.asked = (127, 127);
            }
            123..=127 => {
                let mine = self.voices.iter_mut().filter(|v| v.channel == channel);
                mine.for_each(Voice::let_go);
            }
            _ => {}
        }
    }

    fn strike(&mut self, channel: usize, key: u8, blow: u8) {
        let Some(region) = self.bank.region(self.channels[channel].instrument, key) else {
            return;
        };
        for voice in &mut self.voices {
            if voice.channel == channel
                && (voice.key == key || region.group != 0 && voice.region.group == region.group)
            {
                voice.cut();
            }
        }
        if self.voices.len() >= VOICES {
            let faintest = (0..self.voices.len()).min_by(|&a, &b| {
                let loud = |i: usize| self.voices[i].strength() * self.voices[i].gain;
                loud(a).total_cmp(&loud(b))
            });
            self.voices.swap_remove(faintest.unwrap_or(0));
        }
        let force = f32::from(blow) / 127.0;
        let high = f32::from(key) / 128.0;
        self.voices.push(Voice {
            channel,
            key,
            region,
            held: false,
            loud: Course::new(&region.moves.loud, force, high),
            pitch: Course::new(&region.moves.pitch, force, high),
            gain: force * force * amplitude(region.gain / 10.0),
            at: 0.0,
            age: 0.0,
            was: (0.0, 0.0),
        });
    }

    /// Goes on by `frames`, which it adds to `out`, left and right in turn. Without `out` nothing
    /// is heard, and it takes far less.
    pub(super) fn play(&mut self, frames: usize, mut out: Option<&mut [f32]>) {
        let mut done = 0;
        while done < frames {
            let count = STEP.min(frames - done);
            let mut to = out
                .as_deref_mut()
                .map(|out| &mut out[done * 2..(done + count) * 2]);
            for voice in &mut self.voices {
                let channel = &self.channels[voice.channel];
                sound(
                    voice,
                    channel,
                    &self.bank,
                    self.rate,
                    count,
                    to.as_deref_mut(),
                );
            }
            self.voices.retain(|v| v.loud.stage != Stage::Over);
            done += count;
        }
    }
}

fn sound(
    voice: &mut Voice,
    channel: &Channel,
    bank: &Bank,
    rate: f32,
    count: usize,
    out: Option<&mut [f32]>,
) {
    let (region, dt) = (voice.region, count as f32 / rate);
    let moves = &region.moves;
    voice.loud.step(dt);
    voice.pitch.step(dt);
    voice.age += dt;

    let swings = voice.age - moves.lfo_waits;
    let lfo = if swings > 0.0 {
        (swings * moves.lfo_hz * std::f32::consts::TAU).sin()
    } else {
        0.0
    };
    let wheel = f32::from(channel.wheel) / 127.0;
    let cents = (f32::from(voice.key) - region.key) * 100.0
        + region.cents
        + channel.tuned
        + channel.bend * channel.bend_by
        + lfo * (moves.lfo_to_pitch + moves.wheel_to_pitch * wheel)
        + voice.pitch.level * moves.pitch_by;
    let speed = f64::from((cents / 1_200.0).exp2() * region.wave.rate / rate);

    let square = |v: u8| (f32::from(v) / 127.0).powi(2);
    let gain = MASTER
        * voice.gain
        * voice.strength()
        * square(channel.volume)
        * square(channel.expression)
        * amplitude(lfo * moves.lfo_to_gain / 10.0);
    let pan = ((f32::from(channel.pan) - 64.0) / 64.0 + moves.pan).clamp(-1.0, 1.0);
    let turn = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
    let now = (gain * turn.cos(), gain * turn.sin());

    let (end, round) = match region.round {
        Some((at, len)) => (f64::from(at + len), Some(f64::from(len))),
        None => (f64::from(region.wave.len - 1), None),
    };
    let samples = bank.samples(region.wave);
    let read = |i: usize| f32::from(i16::from_le_bytes([samples[i * 2], samples[i * 2 + 1]]));
    let last = region.wave.len as usize - 1;
    if let Some(out) = out {
        let steps = count as f32;
        let by = ((now.0 - voice.was.0) / steps, (now.1 - voice.was.1) / steps);
        let mut loud = voice.was;
        for pair in out.as_chunks_mut::<2>().0 {
            if voice.at >= end {
                match round {
                    Some(len) => voice.at = end - len + (voice.at - end) % len,
                    None => break,
                }
            }
            let i = (voice.at as usize).min(last);
            // The one after the last of a round is the first.
            let next = match region.round {
                Some((at, len)) if i + 1 >= (at + len) as usize => at as usize,
                _ => (i + 1).min(last),
            };
            let (here, part) = (read(i), voice.at.fract() as f32);
            let value = (here + (read(next) - here) * part) / 32_768.0;
            loud = (loud.0 + by.0, loud.1 + by.1);
            pair[0] += value * loud.0;
            pair[1] += value * loud.1;
            voice.at += speed;
        }
    } else {
        voice.at += speed * count as f64;
        if let Some(len) = round.filter(|_| voice.at >= end) {
            voice.at = end - len + (voice.at - end) % len;
        }
    }
    voice.was = now;
    if round.is_none() && voice.at >= end {
        voice.loud.stage = Stage::Over;
    }
}
