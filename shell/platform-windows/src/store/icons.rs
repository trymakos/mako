//! The store's own icons, drawn from the paths in `icons.txt` at the size they are asked for.

use std::collections::HashMap;

use shell_core::IconBitmap;

/// A piece of an icon: the inside of a path, or a line along it.
struct Piece {
    /// It takes away what is under it, for the gap between two shapes.
    cuts: bool,
    /// `None`: the ink it is asked in.
    colour: Option<u32>,
    /// How wide the line is; `None` when it is filled.
    line: Option<f32>,
    /// Straight pieces, and which of them close a shape.
    runs: Vec<Vec<(f32, f32)>>,
}

struct Icon {
    side: f32,
    pieces: Vec<Piece>,
}

/// Every icon, and what was drawn of them.
pub(super) struct Icons {
    all: HashMap<&'static str, Icon>,
    drawn: HashMap<(&'static str, u32, u32), IconBitmap>,
}

impl Icons {
    pub(super) fn new() -> Self {
        let mut all: HashMap<&'static str, Icon> = HashMap::new();
        let mut name = "";
        for line in include_str!("icons.txt").lines() {
            if let Some(piece) = line.strip_prefix('\t') {
                if let (Some(icon), Some(piece)) = (all.get_mut(name), Piece::read(piece)) {
                    icon.pieces.push(piece);
                }
            } else if let Some((one, side)) = line.split_once(' ') {
                name = one;
                all.insert(name, Icon { side: side.parse().unwrap_or(24.0), pieces: Vec::new() });
            }
        }
        Self { all, drawn: HashMap::new() }
    }

    /// The icon called `name`, `side` pixels square, in `ink` where it has no colour of its own.
    pub(super) fn get(&mut self, name: &str, side: u32, ink: u32) -> Option<&IconBitmap> {
        let (&name, icon) = self.all.get_key_value(name)?;
        // Themes and accents change: what they left behind is not kept for ever.
        if self.drawn.len() > 400 {
            self.drawn.clear();
        }
        Some(self.drawn.entry((name, side, ink)).or_insert_with(|| icon.draw(side, ink)))
    }
}

impl Piece {
    fn read(line: &'static str) -> Option<Self> {
        let (kind, rest) = line.split_once(' ')?;
        let (colour, rest) = rest.split_once(' ')?;
        let (wide, path) = match kind {
            "line" | "cut" => rest.split_once(' ').map(|(wide, path)| (wide.parse().ok().filter(|&wide| wide > 0.0), path))?,
            _ => (None, rest),
        };
        let colour = colour.strip_prefix('#').and_then(|hex| u32::from_str_radix(hex, 16).ok().map(|rgb| match hex.len() {
            3 => [(rgb >> 8) & 15, (rgb >> 4) & 15, rgb & 15].into_iter().fold(0, |all, one| (all << 8) | (one * 17)),
            _ => rgb,
        }));
        Some(Self { cuts: kind == "cut", colour: colour.map(|rgb| 0xFF00_0000 | rgb), line: wide, runs: runs(path) })
    }

    /// How much of the pixel at `(x, y)`, `unit` wide, this piece covers.
    fn cover(&self, x: f32, y: f32, unit: f32) -> f32 {
        let mut near = f32::MAX;
        let mut turns = 0i32;
        for run in &self.runs {
            let closing = self.line.is_none() && run.first() != run.last();
            let last = closing.then(|| (run[run.len() - 1], run[0]));
            for (a, b) in run.windows(2).map(|pair| (pair[0], pair[1])).chain(last) {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let long = dx * dx + dy * dy;
                let t = if long > 0.0 { (((x - a.0) * dx + (y - a.1) * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
                near = near.min((x - a.0 - t * dx).hypot(y - a.1 - t * dy));
                if self.line.is_none() && (a.1 <= y) != (b.1 <= y) && x < a.0 + (y - a.1) / dy * dx {
                    turns += if dy > 0.0 { 1 } else { -1 };
                }
            }
        }
        let past = match self.line {
            Some(wide) => near - wide * 0.5,
            None if turns != 0 => -near,
            None => near,
        };
        (0.5 - past / unit).clamp(0.0, 1.0)
    }
}

impl Icon {
    fn draw(&self, side: u32, ink: u32) -> IconBitmap {
        let unit = self.side / side.max(1) as f32;
        let mut pixels = Vec::with_capacity((side * side) as usize);
        for y in 0..side {
            for x in 0..side {
                let (px, py) = ((x as f32 + 0.5) * unit, (y as f32 + 0.5) * unit);
                let mut out = [0.0f32; 4];
                for piece in &self.pieces {
                    let argb = piece.colour.unwrap_or(ink);
                    let cover = piece.cover(px, py, unit);
                    if piece.cuts {
                        out = out.map(|one| one * (1.0 - cover));
                        continue;
                    }
                    let cover = cover * (argb >> 24) as f32 / 255.0;
                    if cover > 0.0 {
                        let channel = |shift: u32| (argb >> shift & 0xFF) as f32;
                        for (out, new) in out.iter_mut().zip([255.0, channel(16), channel(8), channel(0)]) {
                            *out = new * cover + *out * (1.0 - cover);
                        }
                    }
                }
                pixels.push(out.iter().fold(0, |all, one| all << 8 | (one + 0.5) as u32));
            }
        }
        IconBitmap::new(side, side, pixels)
    }
}

/// The straight runs of an SVG path's `d`.
fn runs(path: &str) -> Vec<Vec<(f32, f32)>> {
    let mut reader = Reader { rest: path };
    let mut all: Vec<Vec<(f32, f32)>> = Vec::new();
    let (mut at, mut start) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
    // The second handle of the last curve, for `S`.
    let mut handle = None;
    let mut command = 'M';
    while let Some(next) = reader.command(command) {
        command = next;
        let near = command.is_ascii_lowercase();
        let base = if near { at } else { (0.0, 0.0) };
        let mut curve = None;
        let point = |reader: &mut Reader| Some((base.0 + reader.number()?, base.1 + reader.number()?));
        let went = match command.to_ascii_uppercase() {
            'M' => point(&mut reader).map(|to| {
                all.push(vec![to]);
                (at, start) = (to, to);
                // More pairs after it are lines.
                command = if near { 'l' } else { 'L' };
            }),
            'L' => point(&mut reader).map(|to| {
                line(&mut all, at, to);
                at = to;
            }),
            'H' => reader.number().map(|x| {
                let to = (base.0 + x, at.1);
                line(&mut all, at, to);
                at = to;
            }),
            'V' => reader.number().map(|y| {
                let to = (at.0, base.1 + y);
                line(&mut all, at, to);
                at = to;
            }),
            'C' | 'S' => (|| {
                let one = if command.eq_ignore_ascii_case(&'S') {
                    handle.map_or(at, |(x, y): (f32, f32)| (2.0 * at.0 - x, 2.0 * at.1 - y))
                } else {
                    point(&mut reader)?
                };
                let (two, to) = (point(&mut reader)?, point(&mut reader)?);
                let from = at;
                for step in 1..=16 {
                    let t = step as f32 / 16.0;
                    let u = 1.0 - t;
                    let on = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
                    let to = (on(from.0, one.0, two.0, to.0), on(from.1, one.1, two.1, to.1));
                    line(&mut all, at, to);
                    at = to;
                }
                curve = Some(two);
                Some(())
            })(),
            'A' => (|| {
                let (rx, ry, _) = (reader.number()?, reader.number()?, reader.number()?);
                let (large, sweep) = (reader.flag()?, reader.flag()?);
                let to = point(&mut reader)?;
                for next in arc(at, to, rx, ry, large, sweep) {
                    line(&mut all, at, next);
                    at = next;
                }
                Some(())
            })(),
            _ => {
                line(&mut all, at, start);
                at = start;
                Some(())
            }
        };
        handle = curve;
        if went.is_none() {
            break;
        }
    }
    all.retain(|run| run.len() > 1);
    all
}

fn line(all: &mut Vec<Vec<(f32, f32)>>, from: (f32, f32), to: (f32, f32)) {
    match all.last_mut() {
        // After a `Z`, what comes next begins again where the shape did.
        Some(run) if run.last() == Some(&from) => run.push(to),
        _ => all.push(vec![from, to]),
    }
}

/// Points along an arc of an ellipse that is not turned, without the first.
fn arc(from: (f32, f32), to: (f32, f32), rx: f32, ry: f32, large: bool, sweep: bool) -> Vec<(f32, f32)> {
    use std::f32::consts::TAU;
    let (mut rx, mut ry) = (rx.abs().max(1e-3), ry.abs().max(1e-3));
    let (hx, hy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let reach = (hx / rx).powi(2) + (hy / ry).powi(2);
    if reach > 1.0 {
        (rx, ry) = (rx * reach.sqrt(), ry * reach.sqrt());
    }
    let over = (rx * hy).powi(2) + (ry * hx).powi(2);
    let far = (((rx * ry).powi(2) - over).max(0.0) / over.max(1e-9)).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (ox, oy) = (far * rx * hy / ry, -far * ry * hx / rx);
    let (cx, cy) = (ox + (from.0 + to.0) / 2.0, oy + (from.1 + to.1) / 2.0);
    let angle = |x: f32, y: f32| (y / ry).atan2(x / rx);
    let first = angle(hx - ox, hy - oy);
    let mut turn = angle(-hx - ox, -hy - oy) - first;
    if sweep && turn < 0.0 {
        turn += TAU;
    } else if !sweep && turn > 0.0 {
        turn -= TAU;
    }
    let steps = ((turn.abs() / TAU * 40.0).ceil() as usize).max(2);
    let along = |step: usize| {
        let a = first + turn * step as f32 / steps as f32;
        (cx + rx * a.cos(), cy + ry * a.sin())
    };
    (1..steps).map(along).chain([to]).collect()
}

struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    fn skip(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', ',', '\n']);
    }

    /// The next command; the last one again when numbers go on.
    fn command(&mut self, last: char) -> Option<char> {
        self.skip();
        let first = self.rest.chars().next()?;
        if first.is_ascii_alphabetic() {
            self.rest = &self.rest[1..];
            return Some(first);
        }
        (!last.eq_ignore_ascii_case(&'Z')).then_some(last)
    }

    fn number(&mut self) -> Option<f32> {
        self.skip();
        let mut dot = false;
        let end = self.rest.char_indices().find(|&(at, ch)| {
            let first_dot = ch == '.' && !dot;
            dot |= ch == '.';
            !(ch.is_ascii_digit() || first_dot || (at == 0 && matches!(ch, '-' | '+')))
        });
        let (number, rest) = self.rest.split_at(end.map_or(self.rest.len(), |(at, _)| at));
        self.rest = rest;
        number.parse().ok()
    }

    /// A flag of an arc, which may have the next number right after it.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let flag = self.rest.chars().next().filter(|ch| matches!(ch, '0' | '1'))?;
        self.rest = &self.rest[1..];
        Some(flag == '1')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(icon: &IconBitmap, x: u32, y: u32) -> u32 {
        icon.bgra_premul[(y * icon.width + x) as usize] >> 24
    }

    #[test]
    fn every_icon_there_is_shows_something() {
        let mut icons = Icons::new();
        let names: Vec<&str> = icons.all.keys().copied().collect();
        assert!(names.len() > 50);
        for name in names {
            let icon = icons.get(name, 32, 0xFF_FFFFFF).unwrap();
            assert!(icon.bgra_premul.iter().map(|&pixel| pixel >> 24).sum::<u32>() > 15 * 255, "{name} is empty");
            // None is cut by its own square.
            let edge = (0..32).any(|at| [(at, 0), (at, 31), (0, at), (31, at)].iter().any(|&(x, y)| alpha(icon, x, y) > 128));
            assert!(!edge, "{name} runs past its edge");
        }
        assert!(icons.get("nothing", 32, 0).is_none());
    }

    #[test]
    fn a_cut_lets_what_is_behind_the_icon_show() {
        let read = |line| Piece::read(line).unwrap();
        let icon = Icon { side: 8.0, pieces: vec![read("fill #f00 M0 0H8V8H0Z"), read("cut - 2 M4 0V8"), read("cut - 0 M0 0H2V8H0Z")] };
        let drawn = icon.draw(8, 0);
        assert_eq!([0, 2, 3, 4, 6].map(|x| alpha(&drawn, x, 4)), [0, 255, 0, 0, 255]);
    }

    #[test]
    fn a_path_is_read_as_a_browser_does() {
        assert_eq!(runs("M1 2h3v4H1z"), [vec![(1.0, 2.0), (4.0, 2.0), (4.0, 6.0), (1.0, 6.0), (1.0, 2.0)]]);
        assert_eq!(runs("m1 1 2 0-1 1.500.5"), [vec![(1.0, 1.0), (3.0, 1.0), (2.0, 2.5)]]);
        let round = runs("M0 5A5 5 0 1 1 10 5a5 5 0 1 1-10 0z");
        assert!(round[0].iter().all(|&(x, y)| ((x - 5.0).hypot(y - 5.0) - 5.0).abs() < 1e-3));
        assert_eq!(runs("M0 0C0 0 4 4 4 4S8 8 8 8")[0].last(), Some(&(8.0, 8.0)));
        assert!(runs("M3 3").is_empty());
    }
}
