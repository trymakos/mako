//! The cover of a song: what Windows finds in the file, and the colours it lends to the window.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use mako_ui::canvas::{Canvas, downscale_bitmap_exact};
use shell_core::IconBitmap;
use shell_ui::RectF;
use windows::Win32::Foundation::SIZE;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
};
use windows::core::PCWSTR;

use crate::media::WakeCallback;
use crate::tracker::{ComStaGuard, to_wide_null};

/// As large as it is ever shown: 300 DIPs, on a display of twice as many dots.
const SIDE: i32 = 600;
/// The colours of the cover are kept in so many places, across and down.
const CELLS: usize = 12;

pub(crate) struct Cover {
    pub art: IconBitmap,
    pub wash: Wash,
}

impl Cover {
    pub(crate) fn new(art: IconBitmap) -> Self {
        let wash = Wash::of(&art);
        Self { art, wash }
    }
}

/// Reads the cover of `path` on a thread of its own, that `wake`s this one when it is done.
pub(crate) fn read(path: PathBuf, wake: WakeCallback) -> Receiver<Option<Cover>> {
    let (tell, told) = channel();
    let _ = std::thread::Builder::new().name("mako-media-cover".into()).spawn(move || {
        let _ = tell.send(art_of(&path).map(Cover::new));
        wake();
    });
    told
}

/// What is in the file, and not the icon of its kind.
fn art_of(path: &Path) -> Option<IconBitmap> {
    let wide = to_wide_null(&path.to_string_lossy());
    let _com = ComStaGuard::init();
    let size = SIZE { cx: SIDE, cy: SIDE };
    // SAFETY: COM is started on this thread until after the last object of it is gone; the bitmap is
    // taken over, and freed, as it is read.
    let bitmap = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(PCWSTR(wide.as_ptr()), None)
            .ok()?
            .GetImage(size, SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT)
            .ok()?
    };
    crate::finder_fs::hbitmap_to_icon_bitmap(bitmap).filter(IconBitmap::is_valid)
}

/// The colours of a cover, so blurred that only they are left of it.
pub(crate) struct Wash {
    cells: Vec<[f32; 3]>,
}

impl Wash {
    fn of(art: &IconBitmap) -> Self {
        let small = downscale_bitmap_exact(art, CELLS as u32, CELLS as u32);
        let split = |dot: u32| [16, 8, 0].map(|shift| (dot >> shift & 0xFF) as f32);
        let mut cells: Vec<[f32; 3]> = small.bgra_premul.iter().map(|&dot| split(dot)).collect();
        cells.resize(CELLS * CELLS, [0.0; 3]);
        // Each takes something of its neighbours, a few times over.
        for _ in 0..3 {
            let before = cells.clone();
            for (i, cell) in cells.iter_mut().enumerate() {
                let (x, y) = (i % CELLS, i / CELLS);
                let (mut sum, mut count) = ([0.0; 3], 0.0);
                for near_y in y.saturating_sub(1)..(y + 2).min(CELLS) {
                    for near_x in x.saturating_sub(1)..(x + 2).min(CELLS) {
                        let near = before[near_y * CELLS + near_x];
                        sum = std::array::from_fn(|c| sum[c] + near[c]);
                        count += 1.0;
                    }
                }
                *cell = sum.map(|c| c / count);
            }
        }
        Self { cells }
    }

    /// Fills `area` with them, `much` of them over `ground`, which it is all as opaque as.
    pub(crate) fn fill(&self, canvas: &mut Canvas<'_>, area: RectF, ground: u32, much: f32) {
        let clip = canvas.clip;
        let (alpha, last) = (ground >> 24, (CELLS - 1) as f32);
        let ground = [16, 8, 0].map(|shift| (ground >> shift & 0xFF) as f32);
        let place = |at: f32| {
            let at = at.clamp(0.0, 1.0) * last;
            let cell = (at as usize).min(CELLS - 2);
            // Without a corner where one goes over into the next.
            let gone = at - cell as f32;
            (cell, gone * gone * (3.0 - 2.0 * gone))
        };
        let mut row = [[0.0_f32; 3]; CELLS];
        for y in clip.y0.max(area.y as i32)..clip.y1.min(area.bottom().ceil() as i32) {
            let (cell, gone) = place((y as f32 + 0.5 - area.y) / area.height);
            for (x, mixed) in row.iter_mut().enumerate() {
                let (above, below) =
                    (self.cells[cell * CELLS + x], self.cells[(cell + 1) * CELLS + x]);
                *mixed = std::array::from_fn(|c| {
                    let here = above[c] + (below[c] - above[c]) * gone;
                    ground[c] + (here - ground[c]) * much
                });
            }
            let line = &mut canvas.pixels[y as usize * canvas.width..][..canvas.width];
            for x in clip.x0.max(area.x as i32)..clip.x1.min(area.right().ceil() as i32) {
                let (cell, gone) = place((x as f32 + 0.5 - area.x) / area.width);
                let (one, next) = (row[cell], row[cell + 1]);
                // A pattern too fine to be seen, where steps of a whole colour would be.
                let grain = f32::from(GRAIN[(y as usize % 4) * 4 + x as usize % 4]) / 16.0;
                let [r, g, b] = std::array::from_fn(|c| {
                    let full = one[c] + (next[c] - one[c]) * gone;
                    ((full * alpha as f32 / 255.0 + grain) as u32).min(alpha)
                });
                line[x as usize] = alpha << 24 | r << 16 | g << 8 | b;
            }
        }
    }
}

const GRAIN: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

#[cfg(test)]
mod tests {
    use super::*;

    fn halves() -> IconBitmap {
        let dots = (0..64 * 64).map(|i| if i % 64 < 32 { 0xFF_C02020 } else { 0xFF_2020C0 });
        IconBitmap::new(64, 64, dots.collect())
    }

    #[test]
    fn the_window_takes_the_colours_of_the_cover_where_they_are_in_it() {
        let cover = Cover::new(halves());
        let (wide, high) = (200, 120);
        let mut dots = vec![0; wide * high];
        let mut canvas = Canvas::new(&mut dots, wide, high);
        let area = RectF::new(0.0, 0.0, wide as f32, high as f32);
        cover.wash.fill(&mut canvas, area, 0xE0_101010, 0.5);
        assert!(dots.iter().all(|dot| dot >> 24 == 0xE0));
        let at = |x: usize| dots[60 * wide + x];
        let (red, blue) = (|dot: u32| dot >> 16 & 0xFF, |dot: u32| dot & 0xFF);
        assert!(red(at(4)) > blue(at(4)) + 40 && blue(at(195)) > red(at(195)) + 40);
        // From one side to the other there is no step to be seen.
        for x in 1..wide {
            assert!(red(at(x)).abs_diff(red(at(x - 1))) <= 3, "{x}");
        }
    }

    #[test]
    fn a_part_of_the_window_gets_what_it_has_when_all_of_it_is_drawn() {
        let cover = Cover::new(halves());
        let area = RectF::new(0.0, 0.0, 90.0, 60.0);
        let mut whole = vec![0; 90 * 60];
        cover.wash.fill(&mut Canvas::new(&mut whole, 90, 60), area, 0xFF_202020, 0.4);
        let mut part = vec![7; 90 * 60];
        let mut canvas = Canvas::new(&mut part, 90, 60);
        let clip = mako_ui::canvas::ClipRect { x0: 20, y0: 10, x1: 50, y1: 33 };
        cover.wash.fill(&mut canvas.with_clip(clip), area, 0xFF_202020, 0.4);
        for (i, (one, other)) in whole.iter().zip(&part).enumerate() {
            let (x, y) = (i % 90, i / 90);
            let is_in = (20..50).contains(&x) && (10..33).contains(&y);
            assert_eq!(*other, if is_in { *one } else { 7 }, "{x} {y}");
        }
    }

    #[test]
    fn a_file_with_no_cover_has_none() {
        assert!(art_of(Path::new(r"C:\Windows\win.ini")).is_none());
        assert!(art_of(Path::new(r"C:\there is no such file.mp3")).is_none());
    }
}
