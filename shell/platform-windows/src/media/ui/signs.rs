//! The signs on the player's controls. They are made of lines and curves, so that each is as sharp in
//! the large button in the middle of a film as in a small one, on any display.

use mako_ui::canvas::Canvas;
use mako_ui::sdf::{circle, polygon, ring, rounded_box, rounded_box_outline, segment};
use shell_ui::RectF;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Sign {
    Play,
    Pause,
    Previous,
    Next,
    /// Ten seconds back, without the number.
    Back,
    Forward,
    /// How loud it is, `0..=1`.
    Volume(f32),
    Muted,
    List,
    Subtitles,
    Speed,
    More,
    /// All of the display, and back to a window.
    Enlarge,
    Shrink,
    Magnifier,
    Plus,
    Minus,
    Repeat,
    RepeatOne,
    Shuffle,
    /// To the page before, and to the one after.
    PageBack,
    PageOn,
    Note,
}

/// Half the width of a line, of half the side of a sign.
const LINE: f32 = 0.095;

/// The distance to the lines from each of `points` to the next.
fn lines(x: f32, y: f32, points: &[(f32, f32)]) -> f32 {
    let each = points.windows(2).map(|ends| segment(x, y, ends[0].0, ends[0].1, ends[1].0, ends[1].1));
    each.fold(f32::MAX, f32::min) - LINE
}

/// A flat shape with its corners rounded by `by`.
fn rounded(x: f32, y: f32, corners: &[(f32, f32)], by: f32) -> f32 {
    polygon(x, y, corners) - by
}

/// The part of a circle that is less than `half` away from the direction `towards`, both in radians.
fn arc(x: f32, y: f32, radius: f32, towards: f32, half: f32) -> f32 {
    let (sin, cos) = towards.sin_cos();
    let (along, beside) = (x * cos + y * sin, (y * cos - x * sin).abs());
    if beside.atan2(along) <= half {
        return (along.hypot(beside) - radius).abs() - LINE;
    }
    let (sin, cos) = half.sin_cos();
    (along - radius * cos).hypot(beside - radius * sin) - LINE
}

fn triangle(x: f32, y: f32, tail: f32, tip: f32, half_height: f32, by: f32) -> f32 {
    rounded(x, y, &[(tail, -half_height), (tip, 0.0), (tail, half_height)], by)
}

/// The body of a loudspeaker.
fn speaker(x: f32, y: f32) -> f32 {
    let cone = [(-0.72, -0.20), (-0.30, -0.56), (-0.30, 0.56), (-0.72, 0.20)];
    rounded(x, y, &cone, 0.09).min(rounded_box(x + 0.74, y, 0.20, 0.27, 0.10))
}

/// An arrow that turns back on itself, from the right end of the top.
fn half_of_repeat(x: f32, y: f32) -> f32 {
    let way = [(-0.86, 0.04), (-0.86, -0.24), (-0.62, -0.48), (0.44, -0.48)];
    lines(x, y, &way).min(rounded(x, y, &[(0.46, -0.76), (0.84, -0.48), (0.46, -0.20)], 0.05))
}

fn half_of_shuffle(x: f32, y: f32) -> f32 {
    let way = [(-0.88, -0.46), (-0.52, -0.46), (0.16, 0.46), (0.48, 0.46)];
    lines(x, y, &way).min(rounded(x, y, &[(0.50, 0.20), (0.86, 0.46), (0.50, 0.72)], 0.05))
}

/// An arrow into the upper right corner, or out of it.
fn to_corner(x: f32, y: f32, is_out: bool) -> f32 {
    let (from, to) = if is_out { (0.22, 0.76) } else { (0.76, 0.18) };
    let side = if is_out { to - 0.46 } else { to + 0.46 };
    lines(x, y, &[(from, -from), (to, -to)]).min(lines(x, y, &[(side, -to), (to, -to), (to, -side)]))
}

impl Sign {
    /// How far `x`, `y` is from it, inside less than nothing. It goes from -1 to 1 across and down.
    fn distance(self, x: f32, y: f32) -> f32 {
        use std::f32::consts::{FRAC_PI_2, PI};
        match self {
            Self::Play => triangle(x, y, -0.50, 0.72, 0.66, 0.16),
            Self::Pause => rounded_box(x.abs() - 0.40, y, 0.20, 0.78, 0.12),
            Self::Next => triangle(x, y, -0.84, -0.12, 0.44, 0.09).min(triangle(x, y, 0.06, 0.78, 0.44, 0.09)),
            Self::Forward => {
                // From the arrow at the top all the way round, but for a gap before its point.
                let gap: f32 = 0.45;
                let round = arc(x, y - 0.08, 0.80, FRAC_PI_2 + gap, PI - gap);
                round.min(rounded(x, y, &[(-0.02, -0.94), (0.30, -0.72), (-0.02, -0.50)], 0.05))
            }
            Self::Previous => Self::Next.distance(-x, y),
            Self::Back => Self::Forward.distance(-x, y),
            Self::Volume(how) => {
                let waves = [(0.0, 0.34), (0.34, 0.66), (0.67, 0.98)];
                let heard = waves.iter().filter(|(from, _)| how > *from);
                heard.fold(speaker(x, y), |near, (_, radius)| near.min(arc(x + 0.12, y, *radius, 0.0, 0.76)))
            }
            Self::Muted => {
                // The line goes through it with a little air at its side.
                let across = segment(x, y, -0.72, -0.72, 0.72, 0.72);
                let heard = Self::Volume(0.5).distance(x, y).max(LINE * 2.4 - across);
                heard.min(across - LINE)
            }
            Self::List => {
                let row = |at: f32| {
                    segment(x, y, -0.36, at, 0.80, at).min(segment(x, y, -0.78, at, -0.76, at)) - LINE * 1.1
                };
                row(-0.54).min(row(0.0)).min(row(0.54))
            }
            Self::Subtitles => {
                let words = [
                    segment(x, y, -0.52, 0.0, -0.10, 0.0),
                    segment(x, y, 0.18, 0.0, 0.52, 0.0),
                    segment(x, y, -0.52, 0.34, 0.08, 0.34),
                    segment(x, y, 0.36, 0.34, 0.52, 0.34),
                ];
                let words = words.into_iter().fold(f32::MAX, f32::min) - LINE * 0.9;
                rounded_box_outline(x, y, 0.86, 0.68, 0.26, LINE).min(words)
            }
            Self::Speed => {
                let round = arc(x, y - 0.12, 0.82, -FRAC_PI_2, 2.2);
                round.min(segment(x, y, 0.0, 0.12, 0.36, -0.34) - LINE).min(circle(x, y - 0.12, 0.17))
            }
            Self::More => circle((x.abs() - 0.32).abs() - 0.32, y, 0.16),
            Self::Enlarge => to_corner(x, y, true).min(to_corner(-x, -y, true)),
            Self::Shrink => to_corner(x, y, false).min(to_corner(-x, -y, false)),
            Self::Magnifier => {
                ring(x + 0.18, y + 0.18, 0.56, LINE).min(segment(x, y, 0.26, 0.26, 0.76, 0.76) - LINE * 1.2)
            }
            Self::Plus => lines(x, y, &[(-0.66, 0.0), (0.66, 0.0)]).min(lines(x, y, &[(0.0, -0.66), (0.0, 0.66)])),
            Self::Minus => lines(x, y, &[(-0.66, 0.0), (0.66, 0.0)]),
            Self::Repeat => half_of_repeat(x, y).min(half_of_repeat(-x, -y)),
            Self::RepeatOne => {
                let one = [(-0.12, -0.10), (0.03, -0.20), (0.03, 0.20)];
                Self::Repeat.distance(x, y).min(lines(x, y, &one))
            }
            Self::Shuffle => half_of_shuffle(x, y).min(half_of_shuffle(x, -y)),
            Self::PageOn => lines(x, y, &[(-0.26, -0.58), (0.30, 0.0), (-0.26, 0.58)]),
            Self::PageBack => Self::PageOn.distance(-x, y),
            Self::Note => {
                let heads = circle(x + 0.52, (y - 0.64) * 1.15, 0.26).min(circle(x - 0.52, (y - 0.46) * 1.15, 0.26));
                let stems = segment(x, y, -0.34, 0.60, -0.34, -0.56).min(segment(x, y, 0.70, 0.42, 0.70, -0.74));
                let beam = [(-0.38, -0.56), (0.74, -0.74), (0.74, -0.50), (-0.38, -0.32)];
                heads.min(stems - LINE * 0.85).min(rounded(x, y, &beam, 0.04))
            }
        }
    }

    /// Draws it with its middle at `cx`, `cy`, as large as a square of `side` pixels.
    pub(super) fn draw(self, canvas: &mut Canvas<'_>, (cx, cy): (f32, f32), side: f32, ink: u32) {
        let half = side * 0.5;
        // A line does not get thinner than a display shows well.
        let more = (0.62 - LINE * half).max(0.0);
        let far = half + 2.0;
        let bounds = RectF::new(cx - far, cy - far, far * 2.0, far * 2.0);
        canvas.fill_sdf(bounds, ink, |x, y| {
            self.distance((x - cx) / half, (y - cy) / half) * half - more
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Sign; 26] = [
        Sign::Play,
        Sign::Pause,
        Sign::Previous,
        Sign::Next,
        Sign::Back,
        Sign::Forward,
        Sign::Volume(0.0),
        Sign::Volume(0.2),
        Sign::Volume(0.5),
        Sign::Volume(1.0),
        Sign::Muted,
        Sign::List,
        Sign::Subtitles,
        Sign::Speed,
        Sign::More,
        Sign::Enlarge,
        Sign::Shrink,
        Sign::Magnifier,
        Sign::Plus,
        Sign::Minus,
        Sign::Repeat,
        Sign::RepeatOne,
        Sign::Shuffle,
        Sign::PageBack,
        Sign::PageOn,
        Sign::Note,
    ];

    fn drawn(sign: Sign, side: usize) -> Vec<u32> {
        let size = side + 12;
        let mut dots = vec![0; size * size];
        let middle = size as f32 * 0.5;
        sign.draw(&mut Canvas::new(&mut dots, size, size), (middle, middle), side as f32, 0xFF_FFFFFF);
        dots
    }

    #[test]
    fn each_sign_stays_in_its_square_and_no_two_look_the_same() {
        for side in [14, 28, 60] {
            let size = side + 12;
            let all: Vec<_> = ALL.iter().map(|&sign| drawn(sign, side)).collect();
            for (sign, dots) in ALL.iter().zip(&all) {
                let ink: u32 = dots.iter().map(|dot| dot >> 24).sum::<u32>() / 255;
                let share = ink as f32 / (side * side) as f32;
                assert!((0.05..0.75).contains(&share), "{sign:?} at {side}: {share}");
                for (i, dot) in dots.iter().enumerate() {
                    let (x, y) = (i % size, i / size);
                    let is_out = x.min(y) < 4 || x.max(y) >= size - 4;
                    assert!(!is_out || dot >> 24 == 0, "{sign:?} at {side} goes out at {x} {y}");
                }
            }
            for (i, one) in all.iter().enumerate() {
                for (j, other) in all.iter().enumerate().skip(i + 1) {
                    let apart = one.iter().zip(other).filter(|(a, b)| a.abs_diff(**b) >> 24 > 90).count();
                    assert!(apart >= side / 5, "{:?} and {:?} at {side}: {apart}", ALL[i], ALL[j]);
                }
            }
        }
    }

    #[test]
    fn what_goes_back_mirrors_what_goes_on() {
        for (back, on) in [
            (Sign::Previous, Sign::Next),
            (Sign::Back, Sign::Forward),
            (Sign::PageBack, Sign::PageOn),
        ] {
            let (back, on) = (drawn(back, 24), drawn(on, 24));
            for (a, b) in back.chunks(36).zip(on.chunks(36)) {
                let near = |(a, b): (&u32, &u32)| (a >> 24).abs_diff(b >> 24) <= 2;
                assert!(a.iter().rev().zip(b).all(near));
            }
        }
    }
}
