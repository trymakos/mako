//! The picture on the question about a file from the internet: a house of steel with a lock for a
//! window and a shark's fin for a chimney, and a yellow triangle on it when there is something to
//! warn about. Drawn from how far each place is from its outlines, so it is sharp at any scale.

type Place = (f32, f32);
type Rgb = [f32; 3];

/// How far the picture reaches past the icon's own 56 DIPs, for its shadow.
pub(super) const AROUND: f32 = 4.0;
const SIDE: f32 = 56.0 + AROUND * 2.0 + 4.0;
/// The house is drawn so much larger than its own measures, which fill 52 DIPs.
const GROWN: f32 = 1.08;

const TOP: Place = (28.0, 7.2);
const EAVES: [Place; 2] = [(5.2, 26.4), (50.8, 26.4)];
const GABLE: [Place; 5] = [(28.0, 9.0), (48.0, 27.0), (48.0, 34.0), (8.0, 34.0), (8.0, 27.0)];
const LOCK: Place = (28.0, 36.2);
/// The yellow triangle: left, top, width and height.
const WARNING: [f32; 4] = [30.5, 30.5, 28.5, 26.0];

fn mix(from: Rgb, to: Rgb, much: f32) -> Rgb {
    let much = much.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * much)
}

fn eased(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn far(at: Place, from: Place) -> f32 {
    (at.0 - from.0).hypot(at.1 - from.1)
}

fn from_line(at: Place, (from, to): (Place, Place)) -> f32 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let along = ((at.0 - from.0) * dx + (at.1 - from.1) * dy) / (dx * dx + dy * dy).max(1e-6);
    let along = along.clamp(0.0, 1.0);
    far(at, (from.0 + dx * along, from.1 + dy * along))
}

/// How far `at` is outside of a shape with these corners, less than 0 within it.
fn from_shape(at: Place, corners: &[Place]) -> f32 {
    let (mut near, mut within) = (f32::MAX, false);
    for (i, &to) in corners.iter().enumerate() {
        let from = corners[(i + corners.len() - 1) % corners.len()];
        near = near.min(from_line(at, (from, to)));
        if (from.1 > at.1) != (to.1 > at.1) {
            within ^= at.0 < (to.0 - from.0) * (at.1 - from.1) / (to.1 - from.1) + from.0;
        }
    }
    if within { -near } else { near }
}

/// The colours in one pixel, one over the other.
#[derive(Default)]
struct Paint {
    rgb: Rgb,
    alpha: f32,
}

impl Paint {
    fn over(&mut self, rgb: Rgb, much: f32) {
        let much = much.clamp(0.0, 1.0);
        for (under, over) in self.rgb.iter_mut().zip(rgb) {
            *under += (over.clamp(0.0, 255.0) - *under) * much;
        }
        self.alpha += (1.0 - self.alpha) * much;
    }

    fn premultiplied(&self) -> u32 {
        let [r, g, b] = self.rgb.map(|part| part.round() as u32);
        ((self.alpha * 255.0).round() as u32) << 24 | r << 16 | g << 8 | b
    }
}

/// The light on the edge of a part: how much its outline there faces up, and how near it is.
fn lit(at: Place, part: impl Fn(Place) -> f32, d: f32, wide: f32, [up, down]: [f32; 2]) -> f32 {
    if d < -6.0 * wide {
        return 0.0;
    }
    let faces = part((at.0, at.1 - 0.5)) - part((at.0, at.1 + 0.5));
    (d.min(0.0) / wide).exp() * faces.clamp(-1.0, 1.0) * if faces > 0.0 { up } else { down }
}

struct House {
    fin: Vec<Place>,
}

impl House {
    fn new() -> Self {
        // Full in front, hollow behind, its point back.
        let bent = |from: Place, by: Place, to: Place| {
            (0..8).map(move |step| {
                let t = step as f32 / 8.0;
                let [a, b, c] = [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t];
                (from.0 * a + by.0 * b + to.0 * c, from.1 * a + by.1 * b + to.1 * c)
            })
        };
        let (foot, point, heel) = ((32.5, 12.5), (47.2, 3.6), (45.6, 21.0));
        let front = bent(foot, (37.5, 4.2), point);
        Self { fin: front.chain(bent(point, (42.6, 10.2), heel)).chain([heel]).collect() }
    }

    fn roof(&self, at: Place) -> f32 {
        from_line(at, (TOP, EAVES[0])).min(from_line(at, (TOP, EAVES[1]))) - 3.1
    }

    fn walls(&self, at: Place) -> f32 {
        let past = ((at.0 - 28.0).abs() - 15.6, (at.1 - 37.6).abs() - 11.0);
        let room = past.0.max(0.0).hypot(past.1.max(0.0)) + past.0.max(past.1).min(0.0) - 4.4;
        room.min(from_shape(at, &GABLE))
    }

    fn fin(&self, at: Place) -> f32 {
        // Far from it nothing is asked of how far.
        if at.0 < 26.0 || at.1 > 28.0 { 6.0 } else { from_shape(at, &self.fin) - 0.7 }
    }

    fn whole(&self, at: Place) -> f32 {
        self.roof(at).min(self.walls(at)).min(self.fin(at))
    }

    /// `within` is how much of the pixel lies inside, by how far the pixel's middle is outside.
    fn paint(&self, paint: &mut Paint, at: Place, within: impl Fn(f32) -> f32) {
        let whole = self.whole(at);
        if whole > 6.0 {
            return;
        }
        let cast = 1.0 - eased(-1.0, 3.4, self.whole((at.0, at.1 - 1.1)));
        paint.over([0.0; 3], 0.34 * cast * (1.0 - within(whole)));
        let brighter = |rgb: Rgb, by: f32| rgb.map(|part| part + by);

        let walls = self.walls(at);
        let steel = mix([203.0, 213.0, 221.0], [120.0, 126.0, 134.0], (at.1 - 14.0) / 39.0);
        let shade = 1.0 - eased(0.0, 5.0, self.roof((at.0, at.1 - 1.0)));
        let steel = steel.map(|part| part * (1.0 - 0.34 * shade));
        let light = lit(at, |at| self.walls(at), walls, 0.8, [50.0, 34.0]);
        paint.over(brighter(steel, light), within(walls));

        let fin = self.fin(at);
        let steel = mix([232.0, 239.0, 244.0], [150.0, 160.0, 170.0], (at.1 - 1.0) / 20.0);
        let light = lit(at, |at| self.fin(at), fin, 0.8, [20.0, 40.0]);
        paint.over(brighter(steel, light), within(fin));

        let roof = self.roof(at);
        let steel = mix([244.0, 248.0, 251.0], [168.0, 178.0, 188.0], (at.1 - 4.0) / 26.0);
        let light = lit(at, |at| self.roof(at), roof, 1.1, [14.0, 46.0]);
        paint.over(brighter(steel, light), within(roof));

        paint_lock(paint, at, within);
    }
}

/// The lock: blue glass in a dark ring, and the hole for its key.
fn paint_lock(paint: &mut Paint, at: Place, within: impl Fn(f32) -> f32) {
    let ring = far(at, LOCK) - 11.4;
    if ring > 2.0 {
        return;
    }
    let down = at.1 - LOCK.1;
    paint.over([255.0; 3], 0.42 * within(far(at, (LOCK.0, LOCK.1 + 0.8)) - 11.4) * (1.0 - within(ring)));
    paint.over(mix([30.0, 34.0, 40.0], [58.0, 64.0, 72.0], down / 22.8 + 0.5), within(ring));

    let glass = ring + 2.7;
    let low = (down / 17.4 + 0.5).clamp(0.0, 1.0);
    let glow = glass.min(0.0).exp() * 70.0 * eased(0.1, 0.9, low);
    let blue = mix([92.0, 196.0, 255.0], [6.0, 88.0, 226.0], low).map(|part| part + glow);
    paint.over(blue, within(glass));
    let shine = ((at.0 - LOCK.0) / 6.4).powi(2) + ((down + 4.6) / 3.3).powi(2);
    paint.over([255.0; 3], 0.42 * (1.0 - eased(0.2, 1.0, shine)) * within(glass + 0.7));

    let key = |at: Place| {
        let [narrow, wide, top, foot] = [0.9, 2.1, LOCK.1 - 1.0, LOCK.1 + 4.6];
        let x = LOCK.0;
        let slot = [(x - narrow, top), (x + narrow, top), (x + wide, foot), (x - wide, foot)];
        (far(at, (x, LOCK.1 - 1.7)) - 2.55).min(from_shape(at, &slot) - 0.45)
    };
    paint.over([0.0, 28.0, 92.0], 0.36 * (1.0 - eased(-0.6, 1.5, key((at.0, at.1 - 0.6)))));
    paint.over([250.0, 253.0, 255.0], within(key(at)));
}

/// A white rim and mark, and yellow darker towards the foot.
fn paint_warning(paint: &mut Paint, at: Place, within: impl Fn(f32) -> f32) {
    let [x, y, w, h] = WARNING;
    let (round, middle) = (h * 0.13, x + w * 0.5);
    let corners = [(middle, y + round), (x + w - round, y + h - round), (x + round, y + h - round)];
    let d = from_shape(at, &corners) - round;
    if d > 3.0 {
        return;
    }
    let down = ((at.1 - y) / h).clamp(0.0, 1.0);
    paint.over([0.0; 3], 0.22 * (1.0 - eased(-1.0, 2.6, d)) * (1.0 - within(d)));
    paint.over([254.0 - 23.0 * down; 3], within(d));
    let bar = from_line(at, ((middle, y + h * 0.36), (middle, y + h * 0.61))) - h * 0.055;
    let mark = bar.min(far(at, (middle, y + h * 0.775)) - h * 0.062);
    let yellow = mix([252.0, 227.0, 66.0], [226.0, 172.0, 53.0], down);
    paint.over(yellow, within(d + h * 0.06) * (1.0 - within(mark)));
}

/// The house at `scale`, with the triangle when `warned`: its pixels (premultiplied) and its side.
/// It starts `AROUND` DIPs before the icon does.
pub(super) fn picture(scale: f32, warned: bool) -> (Vec<u32>, usize) {
    let side = (SIDE * scale).round() as usize;
    let house = House::new();
    let share = |d: f32, scale: f32| (0.5 - d * scale).clamp(0.0, 1.0);
    let place = |i: usize| (i as f32 + 0.5) / scale - AROUND;
    let pixels = (0..side * side).map(|i| {
        let (x, y) = (place(i % side), place(i / side));
        let mut paint = Paint::default();
        let at = ((x - 29.0) / GROWN + 28.0, (y - 28.0) / GROWN + 28.5);
        house.paint(&mut paint, at, |d| share(d, scale * GROWN));
        if warned {
            paint_warning(&mut paint, (x, y), |d| share(d, scale));
        }
        paint.premultiplied()
    });
    (pixels.collect(), side)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_house_fits_its_picture_and_is_warned_about_only_when_asked() {
        for scale in [1.0, 1.25, 2.5] {
            let (plain, side) = picture(scale, false);
            let (warned, _) = picture(scale, true);
            assert_eq!(plain.len(), side * side);
            let at = |x: f32, y: f32| {
                let place = |dips: f32| ((dips + AROUND) * scale) as usize;
                place(y) * side + place(x)
            };
            // Nothing is cut at the edges, and the colours stay within their opacity.
            for i in 0..side {
                for edge in [i, (side - 1) * side + i, i * side, i * side + side - 1] {
                    assert_eq!(warned[edge] >> 24, 0, "{scale}");
                }
            }
            for px in warned.iter().chain(&plain) {
                assert!([16, 8, 0].iter().all(|shift| px >> shift & 0xFF <= px >> 24));
            }
            // The key's white, the blue round it, and the triangle's yellow, only when there is one.
            assert!(plain[at(29.0, 34.5)] & 0xFF > 240 && plain[at(29.0, 34.5)] >> 16 & 0xFF > 240);
            assert!(plain[at(22.5, 36.0)] & 0xFF > (plain[at(22.5, 36.0)] >> 16 & 0xFF) + 80);
            let yellow = |px: u32| px >> 16 & 0xFF > (px & 0xFF) + 100;
            assert!(yellow(warned[at(40.0, 53.0)]) && !yellow(plain[at(40.0, 53.0)]));
        }
    }
}
