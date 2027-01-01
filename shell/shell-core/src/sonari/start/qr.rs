//! A QR code of a text (ISO/IEC 18004), made here: up to version 20, its bytes as they are, with the
//! error correction that a phone reads from a screen.

/// The squares of a code: `side` in a line, and which are dark. The quiet edge round it is not in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Code {
    pub side: usize,
    dark: Vec<bool>,
}

const VERSIONS: usize = 20;

/// How many of its bytes are for correcting the others, and in how many blocks, by version: with
/// about a seventh of it mended (M), or half of that (L) for what is longer.
struct Level {
    bits: u32,
    mend: [u8; VERSIONS],
    blocks: [u8; VERSIONS],
}

const LEVELS: [Level; 2] = [
    Level { bits: 0, mend: [10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26], blocks: [1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16] },
    Level { bits: 1, mend: [7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28], blocks: [1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8] },
];

/// The squares that hold data in a version, in bytes.
fn room(version: usize) -> usize {
    let mut squares = (16 * version + 128) * version + 64;
    if version >= 2 {
        let marks = version / 7 + 2;
        squares -= (25 * marks - 10) * marks - 55;
        if version >= 7 {
            squares -= 36;
        }
    }
    squares / 8
}

impl Level {
    fn holds(&self, version: usize) -> usize {
        room(version) - usize::from(self.mend[version - 1]) * usize::from(self.blocks[version - 1])
    }
}

/// The code of `text`; `None` for nothing, or for more than one holds.
pub fn code_of(text: &str) -> Option<Code> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let long = |version: usize| if version < 10 { 8 } else { 16 };
    let fits = |level: &Level, version: usize| 4 + long(version) + bytes.len() * 8 <= level.holds(version) * 8;
    // The better corrected while it is not much finer for that.
    let (version, level) = LEVELS.iter().find_map(|level| (1..=VERSIONS).find(|&v| fits(level, v)).map(|v| (v, level)))?;
    let mut bits: Vec<bool> = Vec::new();
    let mut put = |value: usize, count: usize| bits.extend((0..count).rev().map(|n| value >> n & 1 == 1));
    put(4, 4);
    put(bytes.len(), long(version));
    for &byte in bytes {
        put(usize::from(byte), 8);
    }
    let holds = level.holds(version);
    bits.resize((bits.len() + 4).min(holds * 8), false);
    bits.resize(bits.len().next_multiple_of(8), false);
    let mut data: Vec<u8> = bits.chunks(8).map(|eight| eight.iter().fold(0, |byte, &bit| byte << 1 | u8::from(bit))).collect();
    data.extend([0xEC, 0x11].into_iter().cycle().take(holds - data.len()));
    let all = mended(&data, version, level);
    // The mask that leaves the least that could be taken for something else.
    (0..8).map(|mask| Grid::new(version).filled(&all, mask, level.bits)).min_by_key(Grid::confusing).map(|grid| Code { side: grid.side, dark: grid.dark })
}

impl Code {
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.side + x]
    }
}

fn times(a: u8, b: u8) -> u8 {
    (0..8).rev().fold(0u8, |sum, n| (sum << 1) ^ ((sum >> 7) * 0x1D) ^ ((b >> n & 1) * a))
}

/// The data in its blocks, each with what mends it, one byte of each at a time.
fn mended(data: &[u8], version: usize, level: &Level) -> Vec<u8> {
    let (blocks, mend) = (usize::from(level.blocks[version - 1]), usize::from(level.mend[version - 1]));
    let all = room(version);
    let (short, each) = (blocks - all % blocks, all / blocks - mend);
    let mut by = vec![0u8; mend];
    by[mend - 1] = 1;
    let mut root = 1;
    for _ in 0..mend {
        for n in 0..mend {
            by[n] = times(by[n], root) ^ by.get(n + 1).copied().unwrap_or(0);
        }
        root = times(root, 2);
    }
    let mut from = 0;
    let parts: Vec<(&[u8], Vec<u8>)> = (0..blocks)
        .map(|n| {
            let part = &data[from..from + each + usize::from(n >= short)];
            from += part.len();
            let mut left = vec![0u8; mend];
            for &byte in part {
                let factor = byte ^ left.remove(0);
                left.push(0);
                left.iter_mut().zip(&by).for_each(|(l, &b)| *l ^= times(b, factor));
            }
            (part, left)
        })
        .collect();
    let data = (0..=each).flat_map(|n| parts.iter().filter_map(move |(part, _)| part.get(n).copied()));
    let mends = (0..mend).flat_map(|n| parts.iter().map(move |(_, left)| left[n]));
    data.chain(mends).collect()
}

#[derive(Clone)]
struct Grid {
    version: usize,
    side: usize,
    dark: Vec<bool>,
    /// What is not data.
    fixed: Vec<bool>,
}

impl Grid {
    fn new(version: usize) -> Self {
        let side = version * 4 + 17;
        let mut grid = Self { version, side, dark: vec![false; side * side], fixed: vec![false; side * side] };
        for n in 0..side {
            grid.fix(6, n, n % 2 == 0);
            grid.fix(n, 6, n % 2 == 0);
        }
        for (cx, cy) in [(3, 3), (side - 4, 3), (3, side - 4)] {
            for y in cy.saturating_sub(4)..=(cy + 4).min(side - 1) {
                for x in cx.saturating_sub(4)..=(cx + 4).min(side - 1) {
                    let far = x.abs_diff(cx).max(y.abs_diff(cy));
                    grid.fix(x, y, far != 2 && far != 4);
                }
            }
        }
        let marks = grid.marks();
        let last = marks.len().saturating_sub(1);
        for (i, &cy) in marks.iter().enumerate() {
            for (k, &cx) in marks.iter().enumerate() {
                // Three of the corners have a larger one.
                if [(0, 0), (0, last), (last, 0)].contains(&(i, k)) {
                    continue;
                }
                for y in cy - 2..=cy + 2 {
                    for x in cx - 2..=cx + 2 {
                        grid.fix(x, y, x.abs_diff(cx).max(y.abs_diff(cy)) != 1);
                    }
                }
            }
        }
        grid.write_kind(0);
        if version >= 7 {
            let left = (0..12).fold(version, |r, _| (r << 1) ^ ((r >> 11) * 0x1F25));
            let bits = version << 12 | left;
            for n in 0..18 {
                let (a, b, dark) = (side - 11 + n % 3, n / 3, bits >> n & 1 == 1);
                grid.fix(a, b, dark);
                grid.fix(b, a, dark);
            }
        }
        grid
    }

    /// Where the small marks go, across and down.
    fn marks(&self) -> Vec<usize> {
        if self.version == 1 {
            return Vec::new();
        }
        let count = self.version / 7 + 2;
        let step = (self.version * 4 + count * 2 + 1) / (count * 2 - 2) * 2;
        std::iter::once(6).chain((0..count - 1).rev().map(|n| self.side - 7 - n * step)).collect()
    }

    fn fix(&mut self, x: usize, y: usize, dark: bool) {
        self.dark[y * self.side + x] = dark;
        self.fixed[y * self.side + x] = true;
    }

    /// Writes how it is corrected and masked, twice.
    fn write_kind(&mut self, kind: u32) {
        let left = (0..10).fold(kind, |r, _| (r << 1) ^ ((r >> 9) * 0x537));
        let bits = (kind << 10 | left) ^ 0x5412;
        let (side, bit) = (self.side, |n: usize| bits >> n & 1 == 1);
        for n in 0..15 {
            match n {
                0..=5 => self.fix(8, n, bit(n)),
                6 | 7 => self.fix(8, n + 1, bit(n)),
                8 => self.fix(7, 8, bit(n)),
                _ => self.fix(14 - n, 8, bit(n)),
            }
            if n < 8 { self.fix(side - 1 - n, 8, bit(n)) } else { self.fix(8, side - 15 + n, bit(n)) }
        }
        self.fix(8, side - 8, true);
    }

    /// The squares of the data in the order it is written: up and down, two at a time, from the right.
    fn way(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let side = self.side;
        let columns = (0..side / 2).map(move |n| side - 1 - n * 2).map(|x| if x <= 6 { x - 1 } else { x });
        let squares = columns.flat_map(move |right| {
            let up = (right + 1) & 2 == 0;
            (0..side).flat_map(move |n| [0, 1].map(|j| (right - j, if up { side - 1 - n } else { n })))
        });
        squares.filter(move |&(x, y)| !self.fixed[y * side + x])
    }

    fn filled(mut self, all: &[u8], mask: u32, level: u32) -> Self {
        self.write_kind(level << 3 | mask);
        let way: Vec<(usize, usize)> = self.way().collect();
        for (n, (x, y)) in way.into_iter().enumerate() {
            let bit = all.get(n / 8).is_some_and(|byte| byte >> (7 - n % 8) & 1 == 1);
            self.dark[y * self.side + x] = bit != masked(mask, x, y);
        }
        self
    }

    /// How much of it could be taken for something else: long lines and squares of one tone, what looks
    /// like a corner's mark, and far more of one tone than of the other.
    fn confusing(&self) -> usize {
        let side = self.side;
        let at = |a: usize, b: usize, across: bool| if across { self.dark[a * side + b] } else { self.dark[b * side + a] };
        let mut sum = 0;
        for across in [true, false] {
            for a in 0..side {
                let (mut run, mut last) = (0, 0u32);
                for b in 0..side {
                    let dark = at(a, b, across);
                    run = if b > 0 && dark == at(a, b - 1, across) { run + 1 } else { 1 };
                    sum += match run {
                        5 => 3,
                        6.. => 1,
                        _ => 0,
                    };
                    last = (last << 1 | u32::from(dark)) & 0x7FF;
                    if b >= 10 && matches!(last, 0b000_0101_1101 | 0b101_1101_0000) {
                        sum += 40;
                    }
                }
            }
        }
        for y in 1..side {
            for x in 1..side {
                let one = self.dark[y * side + x];
                if one == self.dark[y * side + x - 1] && one == self.dark[(y - 1) * side + x] && one == self.dark[(y - 1) * side + x - 1] {
                    sum += 3;
                }
            }
        }
        let dark = self.dark.iter().filter(|d| **d).count();
        sum + (dark * 20).abs_diff(side * side * 10) / (side * side) * 10
    }
}

fn masked(mask: u32, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => (x / 3 + y / 2).is_multiple_of(2),
        5 => x * y % 2 + x * y % 3 == 0,
        6 => (x * y % 2 + x * y % 3).is_multiple_of(2),
        _ => ((x + y) % 2 + x * y % 3).is_multiple_of(2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a code as a phone would: what it says of itself, then its data, each block checked.
    fn read(code: &Code) -> String {
        let version = (code.side - 17) / 4;
        let kind = (0..15).fold(0u32, |bits, n| {
            let (x, y) = match n {
                0..=5 => (8, n),
                6 | 7 => (8, n + 1),
                8 => (7, 8),
                _ => (14 - n, 8),
            };
            bits | u32::from(code.is_dark(x, y)) << n
        }) ^ 0x5412;
        let (level, mask) = (&LEVELS[(kind >> 13) as usize], kind >> 10 & 7);
        assert_eq!((0..5).rev().fold(kind, |r, n| if r >> (n + 10) & 1 == 1 { r ^ 0x537 << n } else { r }), 0, "the kind is whole");
        let grid = Grid::new(version);
        let bits: Vec<bool> = grid.way().map(|(x, y)| code.is_dark(x, y) != masked(mask, x, y)).collect();
        let all: Vec<u8> = bits.as_chunks::<8>().0.iter().map(|b| b.iter().fold(0, |byte, &bit| byte << 1 | u8::from(bit))).collect();
        assert_eq!(all.len(), room(version));
        let (blocks, mend) = (usize::from(level.blocks[version - 1]), usize::from(level.mend[version - 1]));
        let (short, each) = (blocks - all.len() % blocks, all.len() / blocks - mend);
        let mut parts = vec![Vec::new(); blocks];
        let mut from = all.iter().copied();
        for n in 0..=each {
            for (k, part) in parts.iter_mut().enumerate() {
                if n < each || k >= short {
                    part.push(from.next().unwrap());
                }
            }
        }
        let data: Vec<u8> = parts.concat();
        for _ in 0..mend {
            parts.iter_mut().for_each(|part| part.push(from.next().unwrap()));
        }
        for part in &parts {
            let mut root = 1;
            for _ in 0..mend {
                assert_eq!(part.iter().fold(0, |sum, &byte| times(sum, root) ^ byte), 0, "nothing of it to mend");
                root = times(root, 2);
            }
        }
        let wide = data.iter().fold(String::new(), |all, byte| all + &format!("{byte:08b}"));
        let number = |from: usize, count: usize| usize::from_str_radix(&wide[from..from + count], 2).unwrap();
        let long = if version < 10 { 8 } else { 16 };
        assert_eq!(number(0, 4), 4);
        let bytes = (0..number(4, long)).map(|n| number(4 + long + n * 8, 8) as u8).collect();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn what_is_read_is_what_was_written() {
        for long in [1, 14, 15, 26, 60, 100, 150, 213, 214, 300, 500, 666, 700, 858] {
            let text: String = "https://a.example/\u{E9}?q=".chars().chain("0123456789abcdef".chars().cycle()).scan(0, |sum, c| {
                *sum += c.len_utf8();
                (*sum <= long).then_some(c)
            }).collect();
            let code = code_of(&text).unwrap_or_else(|| panic!("{long} bytes"));
            assert_eq!(read(&code), text);
        }
        assert_eq!((code_of(""), code_of(&"x".repeat(900))), (None, None));
    }

    #[test]
    fn a_small_one_is_as_small_as_it_can_be() {
        assert_eq!(code_of("https://a.com").map(|c| c.side), Some(21));
        let code = code_of("https://mako-os.com/").unwrap();
        assert_eq!(code.side, 25);
        // Its three large corners and the small one, as the standard has them.
        let corner = |x: usize, y: usize| (0..7).map(|n| code.is_dark(x + n, y)).collect::<Vec<_>>();
        assert!([corner(0, 0), corner(18, 0), corner(0, 18)].iter().all(|line| line.iter().all(|d| *d)));
        assert!(code.is_dark(18, 18) && !code.is_dark(17, 18) && code.is_dark(16, 18));
        assert!(code.is_dark(8, 17));
    }

    #[test]
    fn it_holds_what_the_standard_says() {
        assert_eq!([1, 2, 7, 10, 14, 20].map(room), [26, 44, 196, 346, 581, 1085]);
        assert_eq!([1, 5, 10, 20].map(|v| LEVELS[0].holds(v)), [16, 86, 216, 669]);
        assert_eq!([1, 5, 10, 20].map(|v| LEVELS[1].holds(v)), [19, 108, 274, 861]);
        assert_eq!([2, 7, 14, 20].map(|v| Grid::new(v).marks()), [vec![6, 18], vec![6, 22, 38], vec![6, 26, 46, 66], vec![6, 34, 62, 90]]);
    }
}
