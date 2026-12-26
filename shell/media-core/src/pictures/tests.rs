use super::*;
use crate::look::Part;

const RED: u32 = 0xFFFF_0000;
const GREEN: u32 = 0xFF00_FF00;
const BLUE: u32 = 0xFF00_00FF;
const WHITE: u32 = 0xFFFF_FFFF;
const BLACK: u32 = 0xFF00_0000;

fn seen(bytes: &[u8], extension: &str) -> Picture {
    match read(bytes, extension) {
        Some(Held::Picture(picture)) => picture,
        other => panic!("{extension}: {other:?}"),
    }
}

fn joined(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

#[test]
fn the_netpbm_ones_read_as_text_and_as_bytes() {
    let text = seen(b"P3 # colours\n2 1\n255\n255 0 0  0 0 255\n", "ppm");
    assert_eq!((text.width, text.height), (2, 1));
    assert_eq!(text.pixels, [RED, BLUE]);
    assert_eq!(seen(b"P6 2 1 255\n\xFF\0\0\0\0\xFF", "ppm"), text);
    assert_eq!(seen(b"P1\n2 1\n10", "pbm").pixels, [BLACK, WHITE]);
    assert_eq!(seen(b"P4\n2 1\n\x80", "pbm").pixels, [BLACK, WHITE]);
    assert_eq!(
        seen(b"P5\n2 1\n65535\n\xFF\xFF\0\0", "pgm").pixels,
        [WHITE, BLACK]
    );
    let pam =
        b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n\xFF\0\0\x80";
    assert_eq!(seen(pam, "pam").pixels, [0x8080_0000]);
    let light = joined(&[b"Pf\n1 2\n-1.0\n", &1f32.to_le_bytes(), &0f32.to_le_bytes()]);
    // The first row of the file is the lowest of the picture.
    assert_eq!(seen(&light, "pfm").pixels, [BLACK, WHITE]);
}

#[test]
fn a_file_that_ends_early_gives_what_it_had() {
    assert_eq!(seen(b"P6 2 1 255\n\xFF\0\0", "ppm").pixels, [RED, 0]);
    assert_eq!(read(b"P6 2", "ppm"), None);
}

#[test]
fn a_size_no_picture_has_asks_for_no_memory() {
    assert_eq!(read(b"P6 4000000000 4000000000 255\n", "ppm"), None);
    assert_eq!(read(b"P6 0 4 255\n", "ppm"), None);
    let huge = joined(&[
        b"qoif",
        &u32::MAX.to_be_bytes(),
        &u32::MAX.to_be_bytes(),
        &[4, 0],
    ]);
    assert_eq!(read(&huge, "qoi"), None);
}

#[test]
fn targa_is_told_from_the_lowest_row_and_may_repeat() {
    let head = |kind: u8, flags: u8| {
        let mut head = [0u8; 18];
        (head[2], head[12], head[14], head[16], head[17]) = (kind, 1, 2, 24, flags);
        head
    };
    let plain = joined(&[&head(2, 0), &[0, 0, 255], &[255, 0, 0]]);
    assert_eq!(seen(&plain, "tga").pixels, [BLUE, RED]);
    let down = joined(&[&head(2, 0x20), &[0, 0, 255], &[255, 0, 0]]);
    assert_eq!(seen(&down, "tga").pixels, [RED, BLUE]);
    let packed = joined(&[&head(10, 0), &[0x81, 0, 255, 0]]);
    assert_eq!(seen(&packed, "tga").pixels, [GREEN, GREEN]);
}

#[test]
fn quite_ok_ones_remember_the_dots_before() {
    let head = joined(&[b"qoif", &4u32.to_be_bytes(), &1u32.to_be_bytes(), &[4, 0]]);
    // Red told whole, red again, one step darker, and the first one out of the memory.
    let at = (255 * 3 + 255 * 11) % 64;
    let file = joined(&[&head, &[0xFE, 255, 0, 0, 0xC0, 0b0101_1010, at as u8]]);
    assert_eq!(seen(&file, "qoi").pixels, [RED, RED, 0xFFFE_0000, RED]);
}

#[test]
fn a_texture_opens_in_blocks_and_in_plain_dots() {
    let head = |flags: u32, code: &[u8; 4], bits: u32, masks: [u32; 4]| {
        let mut all = vec![0u8; 128];
        all[..4].copy_from_slice(b"DDS ");
        let mut put = |at: usize, v: u32| all[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(12, 4);
        put(16, 4);
        put(80, flags);
        put(88, bits);
        for (i, mask) in masks.into_iter().enumerate() {
            put(92 + i * 4, mask);
        }
        all[84..88].copy_from_slice(code);
        all
    };
    let red = 0xF800u16.to_le_bytes();
    let block = joined(&[
        &head(4, b"DXT1", 0, [0; 4]),
        &red,
        &[0, 0],
        &[0, 0, 0, 0b0101_0101],
    ]);
    let picture = seen(&block, "dds");
    assert_eq!(picture.pixels[..12], [RED; 12]);
    assert_eq!(picture.pixels[12..], [BLACK; 4]);
    let masks = [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000];
    let plain = joined(&[
        &head(0x41, &[0; 4], 32, masks),
        &[0, 0, 255, 255].repeat(16),
    ]);
    assert_eq!(seen(&plain, "dds").pixels, [RED; 16]);
}

#[test]
fn an_icon_gives_its_largest_picture() {
    let entry = |side: u8, len: u32, at: u32| {
        joined(&[
            &[side, side, 0, 0, 1, 0, 32, 0],
            &len.to_le_bytes(),
            &at.to_le_bytes(),
        ])
    };
    let png = b"\x89PNG and the rest";
    let dots = joined(&[
        &40u32.to_le_bytes(),
        &1u32.to_le_bytes(),
        &2u32.to_le_bytes(),
        &[1, 0, 32, 0],
        &[0; 24],
        &[0, 0, 255, 255],
        &[0; 4],
    ]);
    let small = entry(1, dots.len() as u32, 38);
    let large = entry(0, png.len() as u32, 38 + dots.len() as u32);
    let both = joined(&[&[0, 0, 1, 0, 2, 0], &small, &large, &dots, png]);
    assert_eq!(read(&both, "ico"), Some(Held::File(png.to_vec())));
    let small = entry(1, dots.len() as u32, 22);
    let one = joined(&[&[0, 0, 2, 0, 1, 0], &small, &dots]);
    assert_eq!(seen(&one, "cur").pixels, [RED]);
}

#[test]
fn pictures_told_as_text_give_their_dots() {
    let bits = b"#define a_width 9\n#define a_height 1\nstatic char a_bits[] = { 0x01, 0x01 };";
    let picture = seen(bits, "xbm");
    assert_eq!(
        (picture.pixels[0], picture.pixels[1], picture.pixels[8]),
        (BLACK, WHITE, BLACK)
    );
    let colours =
        b"static char *a[] = {\"3 1 3 1\",\"a c #FF0000\",\"b c #00F\",\". c None\",\"ab.\"};";
    assert_eq!(seen(colours, "xpm").pixels, [RED, BLUE, 0]);
}

#[test]
fn the_ones_of_the_first_phones_need_their_extension() {
    let bytes = [0, 0, 2, 1, 0x40];
    assert_eq!(seen(&bytes, "wbmp").pixels, [BLACK, WHITE]);
    assert_eq!(read(&bytes, "bin"), None);
}

#[test]
fn photoshops_whole_picture_is_read_without_its_layers() {
    let head = joined(&[
        b"8BPS\0\x01\0\0\0\0\0\0\0\x03",
        &1u32.to_be_bytes(),
        &2u32.to_be_bytes(),
        &[0, 8, 0, 3],
        &[0; 8],
        &4u32.to_be_bytes(),
        &[9; 4],
    ]);
    let plain = joined(&[&head, &[0, 0], &[255, 0], &[0, 0], &[0, 255]]);
    assert_eq!(seen(&plain, "psd").pixels, [RED, BLUE]);
    let packed = joined(&[
        &head,
        &[0, 1, 0, 3, 0, 2, 0, 3],
        &[1, 255, 0],
        &[255, 0],
        &[1, 0, 255],
    ]);
    assert_eq!(seen(&packed, "psd").pixels, [RED, BLUE]);
}

#[test]
fn a_bitmap_with_no_heading_gets_one() {
    let mut bare = vec![0u8; 40];
    bare[0] = 40;
    bare[14] = 8;
    let Some(Held::File(file)) = read(&bare, "dib") else {
        panic!("it is a file");
    };
    assert_eq!(&file[..2], b"BM");
    // Its dots come after a table of 256 colours.
    assert_eq!(file[10..14], (14 + 40 + 1024u32).to_le_bytes());
    assert_eq!(file[14..], bare[..]);
}

/// Any bytes at all: nothing panics, nothing is asked for without an end.
#[test]
fn nonsense_is_refused_and_not_followed() {
    let starts: [&[u8]; 14] = [
        b"P3",
        b"P7",
        b"PF",
        b"qoif",
        b"#?",
        b"8BPS",
        b"\x01\xDA",
        b"SDPX",
        b"\x59\xA6\x6A\x95",
        b"\x76\x2F\x31\x01",
        b"DDS ",
        b"icns",
        b"\0\0\x01\0",
        b"\x0A\x05\x01",
    ];
    let extensions = ["tga", "xbm", "xpm", "xwd", "wbmp", "ico", "dib"];
    let mut seed = 7u32;
    for start in starts.into_iter().chain([&b""[..]]) {
        for extension in extensions {
            let mut bytes = start.to_vec();
            for _ in 0..300 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                bytes.push(if seed >> 30 == 0 {
                    (seed >> 16) as u8
                } else {
                    0
                });
            }
            let _ = read(&bytes, extension);
        }
    }
}

/// `MAKO_MEDIA_SAMPLES` is a folder of files: prints which of its pictures are read here.
#[test]
#[ignore = "reads a folder the caller names"]
fn what_is_read() {
    let Ok(folder) = std::env::var("MAKO_MEDIA_SAMPLES") else {
        return;
    };
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        let held = match read(&std::fs::read(&path).unwrap(), &extension) {
            Some(Held::Picture(p)) => {
                let middle = p.pixels[p.pixels.len() / 2 + p.width as usize / 4];
                format!("{}x{} {middle:08X}", p.width, p.height)
            }
            Some(Held::File(file)) => format!("a file of {}", file.len()),
            None => continue,
        };
        println!("{} | {held}", path.file_name().unwrap().to_string_lossy());
    }
}

/// Two frames of 2x2: all red, then green in a corner that goes away after it.
fn small_gif() -> Vec<u8> {
    joined(&[
        b"GIF89a\x02\0\x02\0\x80\0\0",
        &[255, 0, 0, 0, 255, 0],
        b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\x05\0\0",
        &[0x21, 0xF9, 4, 0, 7, 0, 0, 0],
        &[0x2C, 0, 0, 0, 0, 2, 0, 2, 0, 0, 2, 2, 0x84, 0x51, 0],
        &[0x21, 0xF9, 4, 0b0000_1000, 0, 0, 0, 0],
        &[0x2C, 1, 0, 1, 0, 1, 0, 1, 0, 0, 2, 2, 0x4C, 0x01, 0],
        &[0x3B],
    ])
}

#[test]
fn a_gif_shows_its_frames_one_over_the_other() {
    let gif = Gif::read(small_gif()).unwrap();
    assert_eq!((gif.width, gif.height, gif.len(), gif.rounds), (2, 2, 2, 5));
    let mut stage = Stage::new(2, 2).unwrap();
    let (place, dots) = gif.frame(0).unwrap();
    assert_eq!((place.for_ms, dots.as_slice()), (70, &[RED; 4][..]));
    stage.put(place, &dots);
    let (place, dots) = gif.frame(1).unwrap();
    // Told to show for no time, it shows as long as browsers show it.
    assert_eq!((place.x, place.y, place.for_ms), (1, 1, 100));
    stage.put(place, &dots);
    assert_eq!(stage.shows.pixels, [RED, RED, RED, GREEN]);
    stage.put(
        Place {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            ..place
        },
        &[BLUE],
    );
    assert_eq!(stage.shows.pixels, [BLUE, RED, RED, 0]);
}

#[test]
fn a_frame_may_leave_what_was_there_before_it() {
    let place = Place {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
        for_ms: 100,
        leaves: Leaves::Itself,
        over: true,
    };
    let mut stage = Stage::new(1, 1).unwrap();
    stage.put(place, &[RED]);
    stage.put(
        Place {
            leaves: Leaves::WhatWas,
            ..place
        },
        &[GREEN],
    );
    assert_eq!(stage.shows.pixels, [GREEN]);
    stage.put(place, &[0]);
    assert_eq!(stage.shows.pixels, [RED]);
    stage.put(place, &[0x8000_0080]);
    assert_eq!(stage.shows.pixels, [0xFF7F_0080]);
    // One that hangs out of the picture is cut, and one all outside is not put.
    stage.put(
        Place {
            width: 5,
            height: 5,
            ..place
        },
        &[BLUE; 25],
    );
    assert_eq!(stage.shows.pixels, [BLUE]);
    stage.put(Place { x: 9, ..place }, &[RED]);
    assert_eq!(stage.shows.pixels, [BLUE]);
}

#[test]
fn a_gif_that_ends_early_shows_what_it_had() {
    let whole = small_gif();
    for end in 0..whole.len() {
        if let Some(gif) = Gif::read(whole[..end].to_vec()) {
            for i in 0..gif.len() {
                let _ = gif.frame(i);
            }
        }
    }
}

#[test]
fn a_drawing_tells_its_size_and_takes_its_style_sheet() {
    let of = |text: &str| drawing(text.as_bytes()).unwrap();
    let plain = of("<?xml?><svg width='2in' height=\"96px\"><path d='M0 0'/></svg>");
    assert_eq!((plain.width, plain.height), (192.0, 96.0));
    let shaped = of("<svg viewBox='0 0 40 20'/>");
    assert_eq!((shaped.width, shaped.height), (40.0, 20.0));
    assert_eq!(of("<svg width='100%' viewBox='0,0,8,4'/>").width, 8.0);
    let styled = of(
        "<svg viewBox='0 0 1 1'><style>/* x */.a,.b{fill:red}#n{stroke:blue;}</style>\
         <path class=\"a\" d=''/><g id='n' class='b' style='opacity:1'></g><path/></svg>",
    );
    assert!(
        styled
            .text
            .contains("<path style=\"fill:red;\" class=\"a\" d=''/>"),
        "{}",
        styled.text
    );
    assert!(
        styled
            .text
            .contains("style='fill:red;stroke:blue;opacity:1'"),
        "{}",
        styled.text
    );
    assert!(styled.text.contains("</g><path/></svg>"));
    assert_eq!(drawing(b"<html></html>"), None);
}

fn of(width: u32, height: u32, pixels: &[u32]) -> Picture {
    Picture {
        width,
        height,
        pixels: pixels.to_vec(),
    }
}

#[test]
fn a_smaller_picture_is_the_mean_of_the_larger_one() {
    let four = of(4, 1, &[0xFF00_0000, 0xFF00_00FF, 0xFFFF_FFFF, 0xFFFF_FFFF]);
    let half = scaled(&four, (2, 1), Part::whole((2, 1))).unwrap();
    assert_eq!(half.pixels, [0xFF00_0080, 0xFFFF_FFFF]);
    // Any part of it is the same as when all of it is drawn.
    let noise: Vec<u32> = (0..70 * 50u32)
        .map(|i| i.wrapping_mul(0x9E37_79B9) | 0xFF00_0000)
        .collect();
    let noise = of(70, 50, &noise);
    for whole in [(23, 17), (100, 90), (700, 500), (70, 50)] {
        let all = scaled(&noise, whole, Part::whole(whole)).unwrap();
        let part = Part {
            x: 5,
            y: 3,
            width: 9,
            height: 7,
        };
        let some = scaled(&noise, whole, part).unwrap();
        for y in 0..7 {
            let from = ((y + 3) * whole.0 + 5) as usize;
            assert_eq!(
                some.pixels[(y * 9) as usize..][..9],
                all.pixels[from..from + 9],
                "{whole:?}"
            );
        }
    }
    assert_eq!(
        scaled(&noise, (70, 50), Part::whole((70, 50))).unwrap(),
        noise
    );
}

#[test]
fn a_larger_picture_is_smooth_and_a_much_larger_one_shows_its_dots() {
    let two = of(2, 1, &[0xFF00_0000, 0xFFFF_FFFF]);
    let smooth = scaled(&two, (4, 1), Part::whole((4, 1))).unwrap();
    assert_eq!(
        smooth.pixels,
        [0xFF00_0000, 0xFF3F_3F3F, 0xFFBF_BFBF, 0xFFFF_FFFF]
    );
    let squares = scaled(&two, (8, 1), Part::whole((8, 1))).unwrap();
    assert_eq!(
        squares.pixels[..5],
        [
            0xFF00_0000,
            0xFF00_0000,
            0xFF00_0000,
            0xFF00_0000,
            0xFFFF_FFFF
        ]
    );
}

#[test]
fn a_camera_on_its_side_still_gives_an_upright_picture() {
    // 1 2 3
    // 4 5 6
    let held = of(3, 2, &[1, 2, 3, 4, 5, 6]);
    let turned = |told| upright(held.clone(), told);
    assert_eq!(turned(1), held);
    assert_eq!(turned(0), held);
    assert_eq!(turned(2).pixels, [3, 2, 1, 6, 5, 4]);
    assert_eq!(turned(3).pixels, [6, 5, 4, 3, 2, 1]);
    assert_eq!(turned(4).pixels, [4, 5, 6, 1, 2, 3]);
    assert_eq!(turned(5), of(2, 3, &[1, 4, 2, 5, 3, 6]));
    assert_eq!(turned(6), of(2, 3, &[4, 1, 5, 2, 6, 3]));
    assert_eq!(turned(7), of(2, 3, &[6, 3, 5, 2, 4, 1]));
    assert_eq!(turned(8), of(2, 3, &[3, 6, 2, 5, 1, 4]));
}

#[test]
fn a_picture_turned_a_band_at_a_time_is_the_same() {
    let (w, h) = (5u32, 7u32);
    let held = of(w, h, &(0..w * h).collect::<Vec<_>>());
    for told in 0..=8 {
        let all = upright(held.clone(), told);
        let mut made = Picture::new(all.width, all.height).unwrap();
        for top in (0..h).step_by(3) {
            let rows = 3.min(h - top);
            let dots = &held.pixels[(top * w) as usize..((top + rows) * w) as usize];
            let band = upright(of(w, rows, dots), told);
            let (x, y) = upright_at(told, (top, rows), h);
            for (i, &px) in band.pixels.iter().enumerate() {
                let (bx, by) = (i as u32 % band.width, i as u32 / band.width);
                made.pixels[((y + by) * all.width + x + bx) as usize] = px;
            }
        }
        assert_eq!(made, all, "held as {told}");
    }
}

#[test]
fn a_look_at_the_bands_tells_what_one_at_the_picture_does() {
    let dots: Vec<u32> = (0..90_000u32)
        .map(|i| ((i % 256) << 24) | (i % 7))
        .collect();
    let mut bands = Glance::at(dots.len());
    for band in dots.chunks(1_237) {
        bands.over(band);
    }
    let mut all = Glance::at(dots.len());
    all.over(&dots);
    assert_eq!(
        format!("{bands:?}").split("clear").last(),
        format!("{all:?}").split("clear").last()
    );
    assert_eq!(bands.tells(), Through::Dark);
}

#[test]
fn the_size_is_told_by_the_first_bytes() {
    let png = joined(&[
        b"\x89PNG\r\n\x1A\n\0\0\0\x0DIHDR",
        &[0, 0, 1, 0, 0, 0, 0, 7],
    ]);
    assert_eq!(size_of(&png), Some((256, 7)));
    assert_eq!(size_of(&small_gif()), Some((2, 2)));
    let jpg = [
        0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 9, 9, 0xFF, 0xFF, 0xC4, 0, 2, 0xFF, 0xC2, 0, 11, 8, 0, 5, 1,
        0,
    ];
    assert_eq!(size_of(&jpg), Some((256, 5)));
    let webp = joined(&[
        b"RIFF\0\0\0\0WEBPVP8X",
        &[10, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 4, 0, 0],
    ]);
    assert_eq!(size_of(&webp), Some((10, 5)));
    for end in 0..jpg.len() {
        let _ = size_of(&jpg[..end]);
    }
}

#[test]
fn a_dark_drawing_with_nothing_behind_it_is_known() {
    assert_eq!(seen_through(&of(2, 1, &[RED, GREEN])), Through::No);
    assert_eq!(seen_through(&of(2, 1, &[0xFF00_0000, 0])), Through::Dark);
    assert_eq!(seen_through(&of(2, 1, &[0xFFFF_FFFF, 0])), Through::Light);
}
