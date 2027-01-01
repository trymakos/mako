//! What is measured in one unit, told in another. A unit is known by its sign, which is the same in
//! every language.

/// What a unit is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Measure {
    #[default]
    Length,
    Weight,
    Warmth,
    Volume,
    Speed,
    Area,
    Time,
    Data,
    Pressure,
    Energy,
}

impl Measure {
    pub const ALL: [Self; 10] =
        [Self::Length, Self::Weight, Self::Warmth, Self::Volume, Self::Speed, Self::Area, Self::Time, Self::Data, Self::Pressure, Self::Energy];

    /// The two it begins with.
    pub const fn first(self) -> (&'static str, &'static str) {
        match self {
            Self::Length => ("km", "mi"),
            Self::Weight => ("kg", "lb"),
            Self::Warmth => ("\u{00B0}C", "\u{00B0}F"),
            Self::Volume => ("L", "gal"),
            Self::Speed => ("km/h", "mph"),
            Self::Area => ("m\u{00B2}", "ft\u{00B2}"),
            Self::Time => ("h", "min"),
            Self::Data => ("GB", "MB"),
            Self::Pressure => ("bar", "psi"),
            Self::Energy => ("kcal", "kJ"),
        }
    }
}

/// So many of its measure's own are one of it, and at what of them it begins to count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub sign: &'static str,
    pub measure: Measure,
    one: f64,
    from: f64,
}

const fn unit(measure: Measure, sign: &'static str, one: f64) -> Unit {
    Unit { sign, measure, one, from: 0.0 }
}

use Measure::{Area, Data, Energy, Length, Pressure, Speed, Time, Volume, Warmth, Weight};

pub const UNITS: [Unit; 62] = [
    unit(Length, "mm", 0.001),
    unit(Length, "cm", 0.01),
    unit(Length, "m", 1.0),
    unit(Length, "km", 1000.0),
    unit(Length, "in", 0.0254),
    unit(Length, "ft", 0.3048),
    unit(Length, "yd", 0.9144),
    unit(Length, "mi", 1609.344),
    unit(Length, "nmi", 1852.0),
    unit(Weight, "mg", 0.001),
    unit(Weight, "g", 1.0),
    unit(Weight, "kg", 1000.0),
    unit(Weight, "t", 1e6),
    unit(Weight, "oz", 28.349_523_125),
    unit(Weight, "lb", 453.592_37),
    unit(Weight, "st", 6_350.293_18),
    Unit { sign: "\u{00B0}C", measure: Warmth, one: 1.0, from: 273.15 },
    Unit { sign: "\u{00B0}F", measure: Warmth, one: 5.0 / 9.0, from: 273.15 - 160.0 / 9.0 },
    unit(Warmth, "K", 1.0),
    unit(Volume, "mL", 0.001),
    unit(Volume, "L", 1.0),
    unit(Volume, "m\u{00B3}", 1000.0),
    unit(Volume, "tsp", 0.004_928_921_593_75),
    unit(Volume, "tbsp", 0.014_786_764_781_25),
    unit(Volume, "fl oz", 0.029_573_529_562_5),
    unit(Volume, "cup", 0.236_588_236_5),
    unit(Volume, "pt", 0.473_176_473),
    unit(Volume, "gal", 3.785_411_784),
    unit(Speed, "m/s", 1.0),
    unit(Speed, "km/h", 1.0 / 3.6),
    unit(Speed, "mph", 0.447_04),
    unit(Speed, "kn", 1852.0 / 3600.0),
    unit(Area, "cm\u{00B2}", 0.0001),
    unit(Area, "m\u{00B2}", 1.0),
    unit(Area, "ha", 10_000.0),
    unit(Area, "km\u{00B2}", 1e6),
    unit(Area, "in\u{00B2}", 0.000_645_16),
    unit(Area, "ft\u{00B2}", 0.092_903_04),
    unit(Area, "ac", 4_046.856_422_4),
    unit(Area, "mi\u{00B2}", 2_589_988.110_336),
    unit(Time, "ms", 0.001),
    unit(Time, "s", 1.0),
    unit(Time, "min", 60.0),
    unit(Time, "h", 3600.0),
    unit(Time, "d", 86_400.0),
    unit(Data, "B", 1.0),
    unit(Data, "KB", 1e3),
    unit(Data, "MB", 1e6),
    unit(Data, "GB", 1e9),
    unit(Data, "TB", 1e12),
    unit(Data, "MiB", 1_048_576.0),
    unit(Data, "GiB", 1_073_741_824.0),
    unit(Pressure, "Pa", 1.0),
    unit(Pressure, "kPa", 1000.0),
    unit(Pressure, "bar", 100_000.0),
    unit(Pressure, "psi", 6_894.757_293_168),
    unit(Pressure, "atm", 101_325.0),
    unit(Pressure, "mmHg", 133.322_387_415),
    unit(Energy, "J", 1.0),
    unit(Energy, "kJ", 1000.0),
    unit(Energy, "kcal", 4184.0),
    unit(Energy, "kWh", 3.6e6),
];

pub fn unit_of(sign: &str) -> Option<Unit> {
    UNITS.into_iter().find(|unit| unit.sign == sign)
}

/// All that measure the same as `measure`.
pub fn units_of(measure: Measure) -> impl Iterator<Item = Unit> {
    UNITS.into_iter().filter(move |unit| unit.measure == measure)
}

/// `amount` of `from` in `to`; `None` where one cannot be told in the other.
pub fn told_in(amount: f64, from: Unit, to: Unit) -> Option<f64> {
    (from.measure == to.measure).then(|| ((amount * from.one + from.from) - to.from) / to.one)
}

/// `1.5`, `1,5` or `1.234,5` as a number.
pub fn read_amount(text: &str) -> Option<f64> {
    let text: String = text.trim().chars().filter(|c| !c.is_whitespace()).collect();
    // The last of the two marks is the one before the parts of one.
    let mark = text.rfind(['.', ',']);
    let twice = |c: char| text.matches(c).count() > 1;
    let plain: String = text
        .char_indices()
        .filter_map(|(n, c)| match c {
            '.' | ',' if Some(n) == mark && !twice(c) => Some('.'),
            '.' | ',' => None,
            c => Some(c),
        })
        .collect();
    let right = plain.chars().enumerate().all(|(n, c)| c.is_ascii_digit() || c == '.' || (n == 0 && matches!(c, '-' | '+')));
    plain.parse::<f64>().ok().filter(|n| right && n.is_finite() && n.abs() < 1e15)
}

/// A number with no more places than say something, its thousands apart.
pub fn number(value: f64, mark: &str) -> String {
    let much = value.abs();
    if much != 0.0 && !(1e-6..1e15).contains(&much) {
        return format!("{value:.4e}").replace('.', mark);
    }
    // Seven figures in all.
    let before = if much < 1.0 { 0 } else { much.log10().floor() as i32 + 1 };
    let places = if much < 1.0 && much > 0.0 { (6 - much.log10().floor() as i32).clamp(0, 12) } else { (7 - before).max(0) } as usize;
    let said = format!("{value:.places$}");
    let said = if said.contains('.') { said.trim_end_matches('0').trim_end_matches('.') } else { &said };
    let (whole, part) = said.split_once('.').unwrap_or((said, ""));
    let whole = apart(whole, if mark == "," { '.' } else { ',' });
    let whole = if whole == "-0" && part.is_empty() { "0".to_string() } else { whole };
    if part.is_empty() { whole } else { whole + mark + part }
}

/// The digits of `whole` in threes.
pub(super) fn apart(whole: &str, by: char) -> String {
    let (sign, digits) = whole.strip_prefix('-').map_or(("", whole), |digits| ("-", digits));
    let mut out = String::from(sign);
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n) % 3 == 0 {
            out.push(by);
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(amount: f64, from: &str, to: &str) -> f64 {
        told_in(amount, unit_of(from).unwrap(), unit_of(to).unwrap()).unwrap()
    }

    #[test]
    fn each_is_told_in_the_others_and_back() {
        for (amount, from, to, right) in [
            (30.0, "\u{00B0}C", "\u{00B0}F", 86.0),
            (-40.0, "\u{00B0}F", "\u{00B0}C", -40.0),
            (0.0, "K", "\u{00B0}C", -273.15),
            (5.0, "km", "mi", 3.106_856),
            (70.0, "kg", "lb", 154.323_584),
            (1.0, "ac", "m\u{00B2}", 4_046.856_422),
            (1.0, "GiB", "MB", 1_073.741_824),
            (100.0, "km/h", "m/s", 27.777_778),
            (1.0, "atm", "mmHg", 760.0),
        ] {
            assert!((told(amount, from, to) - right).abs() < 1e-3, "{amount} {from} in {to}: {}", told(amount, from, to));
        }
        for from in UNITS {
            for to in units_of(from.measure) {
                let there = told_in(12.5, from, to).unwrap();
                assert!((told_in(there, to, from).unwrap() - 12.5).abs() < 1e-6, "{} {}", from.sign, to.sign);
            }
            assert_eq!(UNITS.iter().filter(|u| u.sign == from.sign).count(), 1, "{}", from.sign);
        }
        assert_eq!(told_in(1.0, unit_of("m").unwrap(), unit_of("kg").unwrap()), None);
        for measure in Measure::ALL {
            let (a, b) = measure.first();
            assert_eq!((unit_of(a).unwrap().measure, unit_of(b).unwrap().measure), (measure, measure));
        }
    }

    #[test]
    fn an_amount_is_read_however_it_is_written() {
        for (text, right) in [("1.5", 1.5), ("1,5", 1.5), ("1.234,5", 1234.5), ("1,234.5", 1234.5), ("1.234.567", 1_234_567.0), ("-3", -3.0), (" 2 500 ", 2500.0), (".5", 0.5)] {
            assert_eq!(read_amount(text), Some(right), "{text}");
        }
        for text in ["", "x", "1e9", "inf", "--1", "1-2", "."] {
            assert_eq!(read_amount(text), None, "{text}");
        }
    }

    #[test]
    fn a_number_says_no_more_than_it_knows() {
        for (value, right) in [(86.0, "86"), (3.106_855_96, "3,106856"), (1_234_567.8, "1.234.568"), (0.000_123, "0,000123"), (0.0, "0"), (-0.0, "0"), (100.0, "100"), (-1234.5, "-1.234,5"), (999_999.96, "1.000.000")] {
            assert_eq!(number(value, ","), right, "{value}");
        }
        assert_eq!((number(1.5, "."), number(3.0e20, ",")), ("1.5".into(), "3,0000e20".into()));
    }
}
