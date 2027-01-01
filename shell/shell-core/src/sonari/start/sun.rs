//! When the sun rises and sets on a day at a place, and how much of the moon is lit: worked out here,
//! nothing is asked of anyone. Good to a minute or two, as the almanacs' short formulas are.

use crate::calendar::date::Date;

/// The sun of a day at a place, in minutes since that day began in UTC; they go past its ends where the
/// place's own day does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunDay {
    /// When it rises and when it sets; neither where it does not that day.
    pub over: Option<(f64, f64)>,
    /// When it is the highest.
    pub noon: f64,
    /// It does not set that day, or does not rise.
    pub up: bool,
}

/// The sun is said to rise when its upper edge is seen, the air bending its light up.
const EDGE: f64 = -0.833;
/// From one new moon to the next, in days.
const MONTH: f64 = 29.530_588_853;
/// A new moon: the 6th of January of 2000, at 18:14 UTC, in days since 1970.
const NEW_MOON: f64 = 10_962.759_722;
const DAY_MS: f64 = 86_400_000.0;

/// The sun on `date` at a place told in tenths of a degree, north and east.
pub fn sun_day(date: Date, (latitude, longitude): (i32, i32)) -> SunDay {
    let (north, east) = ((f64::from(latitude) / 10.0).clamp(-89.9, 89.9).to_radians(), f64::from(longitude) / 10.0);
    // Centuries since the year 2000, at about the place's noon.
    let days = (date.to_days() - Date::new(2000, 1, 1).to_days()) as f64 - east / 360.0;
    let t = days / 36_525.0;
    let mean = (280.466_46 + t * (36_000.769_83 + t * 0.000_303_2)).rem_euclid(360.0).to_radians();
    let round = (357.529_11 + t * (35_999.050_29 - 0.000_153_7 * t)).to_radians();
    let off = 0.016_708_634 - t * (0.000_042_037 + 0.000_000_126_7 * t);
    let middle = (round.sin() * (1.914_602 - t * (0.004_817 + 0.000_014 * t)) + (2.0 * round).sin() * (0.019_993 - 0.000_101 * t) + (3.0 * round).sin() * 0.000_289).to_radians();
    let node = (125.04 - 1_934.136 * t).to_radians();
    let seen = mean + middle - (0.005_69 + 0.004_78 * node.sin()).to_radians();
    let tilt = (23.439_291 - 0.013_004_2 * t + 0.002_56 * node.cos()).to_radians();
    let high = (tilt.sin() * seen.sin()).asin();
    let y = (tilt * 0.5).tan().powi(2);
    // How far the sun's noon is from the clocks', in minutes.
    let ahead = 4.0
        * (y * (2.0 * mean).sin() - 2.0 * off * round.sin() + 4.0 * off * y * round.sin() * (2.0 * mean).cos()
            - 0.5 * y * y * (4.0 * mean).sin()
            - 1.25 * off * off * (2.0 * round).sin())
        .to_degrees();
    let noon = 720.0 - 4.0 * east - ahead;
    let turn = (EDGE.to_radians().sin() - north.sin() * high.sin()) / (north.cos() * high.cos());
    let over = (-1.0..=1.0).contains(&turn).then(|| {
        let half = 4.0 * turn.acos().to_degrees();
        (noon - half, noon + half)
    });
    SunDay { over, noon, up: turn < -1.0 }
}

/// How the moon is called by what is lit of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Phase {
    #[default]
    New,
    Growing,
    FirstQuarter,
    MostlyLit,
    Full,
    LessLit,
    LastQuarter,
    Waning,
}

impl Phase {
    pub const ALL: [Self; 8] = [Self::New, Self::Growing, Self::FirstQuarter, Self::MostlyLit, Self::Full, Self::LessLit, Self::LastQuarter, Self::Waning];
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moon {
    /// How far it is on its way from new to new, `0..1`: at a half it is full.
    pub part: f64,
}

/// The moon at a moment, in milliseconds since 1970.
pub fn moon_at(ms: u64) -> Moon {
    let age = ms as f64 / DAY_MS - NEW_MOON;
    let even = |days: f64| (days / MONTH).rem_euclid(1.0);
    // Its way is not a circle, nor is ours: the two largest of what that makes of it, in days.
    let turns = |days: f64, of: f64| (days / of * std::f64::consts::TAU).sin();
    let since = ms as f64 / DAY_MS - 10_957.5;
    let by = 0.41 * turns(since - 20.31, 27.554_55) - 0.17 * turns(since - 2.8, 365.259_6);
    Moon { part: even(age + by) }
}

impl Moon {
    /// How much of its face is lit, `0..=1`.
    pub fn lit(self) -> f64 {
        (1.0 - (self.part * std::f64::consts::TAU).cos()) * 0.5
    }

    /// The new, the full and the half moons are so called for the day they are on and no longer.
    pub fn phase(self) -> Phase {
        let day = 0.5 / MONTH * 1.4;
        let near = |at: f64| (self.part - at).abs() < day || (self.part - at).abs() > 1.0 - day;
        match self.part {
            _ if near(0.0) => Phase::New,
            _ if near(0.25) => Phase::FirstQuarter,
            _ if near(0.5) => Phase::Full,
            _ if near(0.75) => Phase::LastQuarter,
            p if p < 0.25 => Phase::Growing,
            p if p < 0.5 => Phase::MostlyLit,
            p if p < 0.75 => Phase::LessLit,
            _ => Phase::Waning,
        }
    }

    /// Whole days until it is so far on its way again: `0.5` for the next full moon.
    pub fn days_to(self, part: f64) -> i64 {
        ((part - self.part).rem_euclid(1.0) * MONTH).round() as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: f64) -> String {
        let m = minutes.round().rem_euclid(1440.0) as i32;
        format!("{:02}:{:02}", m / 60, m % 60)
    }

    #[test]
    fn the_sun_rises_and_sets_when_the_almanacs_say() {
        // Greenwich on the solstices of 2025, and São Paulo (three hours behind) on Christmas Day.
        let of = |date, place, off: f64| sun_day(date, place).over.map(|(up, down)| (at(up + off), at(down + off))).unwrap();
        let near = |said: String, right: &str| {
            let minutes = |t: &str| t[..2].parse::<i32>().unwrap() * 60 + t[3..].parse::<i32>().unwrap();
            assert!((minutes(&said) - minutes(right)).abs() <= 3, "{said} for {right}");
        };
        let (up, down) = of(Date::new(2025, 6, 21), (515, 0), 60.0);
        near(up, "04:43");
        near(down, "21:21");
        let (up, down) = of(Date::new(2025, 12, 21), (515, 0), 0.0);
        near(up, "08:04");
        near(down, "15:53");
        let (up, down) = of(Date::new(2026, 12, 25), (-235, -466), -180.0);
        near(up, "05:19");
        near(down, "18:54");
    }

    #[test]
    fn far_north_it_neither_sets_nor_rises() {
        let tromso = (696, 190);
        let (summer, winter) = (sun_day(Date::new(2026, 6, 21), tromso), sun_day(Date::new(2026, 12, 21), tromso));
        assert!(summer.over.is_none() && summer.up);
        assert!(winter.over.is_none() && !winter.up);
        for (north, east) in [(900, 0), (-900, 1800), (0, -1800)] {
            let day = sun_day(Date::new(2026, 3, 20), (north, east));
            assert!(day.noon.is_finite() && day.over.is_none_or(|(a, b)| a < b));
        }
    }

    #[test]
    fn the_moon_is_full_when_it_was() {
        let ms = |y: i32, m: u8, d: u8, h: f64| ((Date::new(y, m, d).to_days() as f64 + h / 24.0) * DAY_MS) as u64;
        // The full moons and the new ones of the almanacs, UTC.
        for (when, part) in [
            (ms(2024, 9, 18, 2.6), 0.5),
            (ms(2025, 3, 14, 6.9), 0.5),
            (ms(2025, 10, 7, 3.8), 0.5),
            (ms(2026, 3, 3, 11.6), 0.5),
            (ms(2024, 4, 8, 18.3), 0.0),
            (ms(2026, 8, 12, 17.6), 0.0),
        ] {
            let moon = moon_at(when);
            let far = (moon.part - part).abs().min(1.0 - (moon.part - part).abs()) * MONTH;
            assert!(far < 0.5, "{far} days off at {when}");
            assert_eq!(moon.phase(), if part == 0.5 { Phase::Full } else { Phase::New });
            assert!((moon.lit() - part * 2.0).abs() < 0.02);
        }
        assert_eq!(Moon { part: 0.25 }.days_to(0.5), 7);
        assert_eq!(Moon { part: 0.6 }.days_to(0.5), 27);
        let all: Vec<Phase> = (0..8).map(|n| Moon { part: f64::from(n) / 8.0 }.phase()).collect();
        assert_eq!(all, Phase::ALL);
    }
}
