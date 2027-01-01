//! What the European Central Bank says one euro is worth in other currencies: its file of the day,
//! and how one is turned into another by it.

use crate::calendar::date::Date;

/// Where it is asked for: the bank's own file, with no key and nothing told of who asks.
pub const RATES_HOST: &str = "www.ecb.europa.eu";
pub const RATES_PATH: &str = "/stats/eurofxref/eurofxref-daily.xml";

/// The currencies it has, by what they are used for the most here, each with its sign.
pub const CURRENCIES: [(&str, &str); 30] = [
    ("USD", "$"),
    ("EUR", "\u{20AC}"),
    ("BRL", "R$"),
    ("GBP", "\u{00A3}"),
    ("JPY", "\u{00A5}"),
    ("CHF", "Fr"),
    ("CAD", "C$"),
    ("AUD", "A$"),
    ("CNY", "CN\u{00A5}"),
    ("MXN", "MX$"),
    ("INR", "\u{20B9}"),
    ("KRW", "\u{20A9}"),
    ("CZK", "K\u{010D}"),
    ("DKK", "kr"),
    ("HKD", "HK$"),
    ("HUF", "Ft"),
    ("IDR", "Rp"),
    ("ILS", "\u{20AA}"),
    ("ISK", "kr"),
    ("MYR", "RM"),
    ("NOK", "kr"),
    ("NZD", "NZ$"),
    ("PHP", "\u{20B1}"),
    ("PLN", "z\u{0142}"),
    ("RON", "lei"),
    ("SEK", "kr"),
    ("SGD", "S$"),
    ("THB", "\u{0E3F}"),
    ("TRY", "\u{20BA}"),
    ("ZAR", "R"),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rates {
    /// The day they are of, as the bank writes it: `2026-12-30`.
    pub day: String,
    /// How many of each make a euro.
    of_euro: Vec<(String, f64)>,
}

/// Reads the bank's file: every `currency='USD' rate='1.05'` of it.
pub fn read_rates(raw: &str) -> Option<Rates> {
    let told = |part: &str, name: &str| {
        let at = part.find(name)? + name.len();
        let mark = part[at..].chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        let rest = &part[at + 1..];
        rest.find(mark).map(|end| rest[..end].to_string())
    };
    let day = told(raw, "time=")?;
    let of_euro: Vec<(String, f64)> = raw
        .split("<Cube")
        .filter_map(|part| Some((told(part, "currency=")?, told(part, "rate=")?.parse::<f64>().ok().filter(|r| r.is_finite() && *r > 0.0)?)))
        .collect();
    (!of_euro.is_empty()).then_some(Rates { day, of_euro })
}

impl Rates {
    fn a_euro_in(&self, currency: &str) -> Option<f64> {
        if currency == "EUR" { Some(1.0) } else { self.of_euro.iter().find(|(c, _)| c == currency).map(|(_, rate)| *rate) }
    }

    /// The day they are of.
    pub fn of(&self) -> Option<Date> {
        let mut parts = self.day.split('-');
        let mut next = || parts.next()?.parse::<i32>().ok();
        let (year, month, day) = (next()?, next()?, next()?);
        Some(Date::new(year, u8::try_from(month).ok()?, u8::try_from(day).ok()?))
    }

    /// How many of `to` one of `from` is.
    pub fn rate(&self, from: &str, to: &str) -> Option<f64> {
        Some(self.a_euro_in(to)? / self.a_euro_in(from)?)
    }

    /// As it is kept until the next, and read again by [`read_rates`].
    pub fn written(&self) -> String {
        let of = |(currency, rate): &(String, f64)| format!("<Cube currency='{currency}' rate='{rate}'/>");
        format!("<Cube time='{}'>{}", self.day, self.of_euro.iter().map(of).collect::<String>())
    }
}

/// An amount as money is written: two places after the mark, more for what is worth very little.
pub fn money(amount: f64, mark: &str) -> String {
    let places = if amount != 0.0 && amount.abs() < 0.1 { 4 } else { 2 };
    let said = format!("{amount:.places$}");
    let (whole, part) = said.split_once('.').unwrap_or((&said, ""));
    super::units::apart(whole, if mark == "," { '.' } else { ',' }) + mark + part
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = "<gesmes:Envelope><Cube><Cube time='2026-12-30'><Cube currency='USD' rate='1.05'/><Cube currency='BRL' rate='6.3'/><Cube currency='BAD' rate='no'/></Cube></Cube>";

    #[test]
    fn one_is_turned_into_another_by_the_euro() {
        let rates = read_rates(DAY).unwrap();
        assert_eq!(rates.day, "2026-12-30");
        assert!((rates.rate("USD", "BRL").unwrap() - 6.0).abs() < 1e-9);
        assert_eq!((rates.rate("EUR", "BRL"), rates.rate("EUR", "EUR"), rates.rate("BAD", "USD")), (Some(6.3), Some(1.0), None));
        assert_eq!(read_rates(&rates.written()), Some(rates));
        assert_eq!((read_rates(""), read_rates("<html>time='x'</html>")), (None, None));
    }

    #[test]
    fn money_is_written_as_it_is_read() {
        assert_eq!((money(1234567.891, ","), money(1234.5, "."), money(0.0123, ",")), ("1.234.567,89".into(), "1,234.50".into(), "0,0123".into()));
        assert_eq!((money(-1000.0, "."), money(0.0, "."), money(999.999, ".")), ("-1,000.00".into(), "0.00".into(), "1,000.00".into()));
    }
}
