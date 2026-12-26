use std::io::Cursor;

use super::*;

/// The whole of what `file` becomes.
fn whole(file: &[u8], extension: &str) -> Option<(Wrapping, Vec<u8>)> {
    let mut old = Cursor::new(file);
    let new = rewrap(&mut old, extension)?;
    let mut out = vec![0; new.size() as usize];
    assert_eq!(new.read_at(0, &mut out, &mut old).unwrap(), out.len());
    // Taken in small parts it is the same, wherever they begin.
    let mut parts = Vec::new();
    let mut part = [0u8; 7];
    while let count @ 1.. = new
        .read_at(parts.len() as u64, &mut part, &mut old)
        .unwrap()
    {
        parts.extend_from_slice(&part[..count]);
    }
    assert!(parts == out);
    Some((new.wrapping, out))
}

fn joined(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

#[test]
fn sun_and_apple_sound_becomes_a_wav_with_its_bytes_turned() {
    let head = [24u32, 4, 3, 8_000, 1].map(u32::to_be_bytes).concat();
    let file = joined(&[b".snd", &head, &[1, 2, 3, 4]]);
    let (wrapping, wav) = whole(&file, "au").unwrap();
    assert_eq!(wrapping, Wrapping::Wav);
    assert_eq!(wav[40..], [4, 0, 0, 0, 2, 1, 4, 3]);
    assert_eq!(wav[24..28], 8_000u32.to_le_bytes());

    let common = joined(&[
        b"COMM\0\0\0\x12",
        &[0, 1, 0, 0, 0, 2, 0, 16],
        // 44100 in eighty bits.
        &[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0],
    ]);
    let sound = joined(&[b"SSND\0\0\0\x0C", &[0; 8], &[1, 2, 3, 4]]);
    let file = joined(&[b"FORM\0\0\0\0AIFF", &common, &sound]);
    let (_, wav) = whole(&file, "aif").unwrap();
    assert_eq!(wav[24..28], 44_100u32.to_le_bytes());
    assert_eq!(wav[44..], [2, 1, 4, 3]);
}

#[test]
fn the_values_of_the_telephone_are_opened() {
    let format = joined(&[
        &[7, 0, 1, 0],
        &8_000u32.to_le_bytes(),
        &8_000u32.to_le_bytes(),
    ]);
    let file = joined(&[
        b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0",
        &format,
        &[1, 0, 8, 0],
        b"data\x04\0\0\0",
        &[0xFF, 0x7F, 0x00, 0x80],
    ]);
    let (_, wav) = whole(&file, "wav").unwrap();
    let values: Vec<i16> = wav[44..]
        .as_chunks::<2>().0.iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(values, [0, 0, -32_124, 32_124]);
    assert_eq!(
        (a_law(0xD5), a_law(0x55), a_law(0xAA), a_law(0x2A)),
        (8, -8, 32_256, -32_256)
    );
    // A plain WAV needs nothing of this.
    let mut plain = file;
    plain[20] = 1;
    assert!(rewrap(&mut Cursor::new(plain), "wav").is_none());
}

#[test]
fn a_film_keeps_its_frames_and_gains_a_wrapping() {
    let frame = |time: u64, bytes: &[u8]| {
        joined(&[
            &(bytes.len() as u32).to_le_bytes(),
            &time.to_le_bytes(),
            bytes,
        ])
    };
    let file = joined(&[
        b"DKIF\0\0\x20\0VP80",
        &[64, 0, 36, 0],
        &10u32.to_le_bytes(),
        &1u32.to_le_bytes(),
        &[0; 8],
        &frame(0, &[0x10, 0xAA, 0xAA]),
        &frame(1, &[0x11, 0xBB]),
        &frame(40, &[0x10, 0xCC]),
    ]);
    let (wrapping, film) = whole(&file, "ivf").unwrap();
    assert_eq!(wrapping, Wrapping::Matroska);
    assert_eq!(film[..4], [0x1A, 0x45, 0xDF, 0xA3]);
    // A key frame, the next a tenth of a second on, and one in a cluster of its own.
    let has = |part: &[u8]| film.windows(part.len()).any(|w| w == part);
    assert!(has(&[
        0xA3, 0x10, 0, 0, 7, 0x81, 0, 0, 0x80, 0x10, 0xAA, 0xAA
    ]));
    assert!(has(&[0xA3, 0x10, 0, 0, 6, 0x81, 3, 0xE8, 0, 0x11, 0xBB]));
    assert!(has(&[
        0xE7, 0x88, 0, 0, 0, 0, 0, 0, 0x9C, 0x40, 0xA3, 0x10, 0, 0, 6
    ]));
    // Everything in it is as long as it says.
    let segment = film
        .windows(4)
        .position(|w| w == [0x18, 0x53, 0x80, 0x67])
        .unwrap();
    let told = u64::from_be_bytes(film[segment + 4..segment + 12].try_into().unwrap());
    assert_eq!(told & 0xFF_FFFF_FFFF, (film.len() - segment - 12) as u64);
}

#[test]
fn a_seek_goes_where_a_cluster_begins() {
    let frame = [1u8, 0, 0, 0];
    let mut file = b"DKIF\0\0\x20\0VP80\x40\0\x24\0\x0A\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\0".to_vec();
    for i in 0..100u64 {
        file.extend(joined(&[
            &frame,
            &i.to_le_bytes(),
            &[u8::from(i % 10 != 0)],
        ]));
    }
    let (_, film) = whole(&file, "ivf").unwrap();
    let start = film
        .windows(4)
        .position(|w| w == [0x18, 0x53, 0x80, 0x67])
        .unwrap()
        + 12;
    let places: Vec<usize> = film
        .windows(2)
        .enumerate()
        .filter(|(_, w)| *w == [0xF1, 0x88])
        .map(|(i, _)| u64::from_be_bytes(film[i + 2..i + 10].try_into().unwrap()) as usize)
        .collect();
    assert_eq!(places.len(), 10);
    for at in places {
        assert_eq!(film[start + at..start + at + 4], [0x1F, 0x43, 0xB6, 0x75]);
    }
}

#[test]
fn the_sound_of_a_tape_is_gathered_from_where_it_lies() {
    let mut frame = vec![0u8; 144_000];
    // The first value of each channel: in the first stretch of the tape, and in the seventh.
    for (run, v) in [(0, 0x40), (6, 0xC0)] {
        frame[run * 12_000 + 6 * 80 + 8] = v;
    }
    let sound = frames::tape(&frame, 4, true);
    let value = |i: usize| f32::from_le_bytes(sound[i * 4..i * 4 + 4].try_into().unwrap());
    assert_eq!((value(0), value(1), value(2)), (0.5, -0.5, 0.0));
}

#[test]
fn nonsense_is_refused_and_not_followed() {
    let starts: [&[u8]; 14] = [
        b"FORM\0\0\0\0AIFF",
        b".snd",
        b"caff\0\x01\0\0",
        b"riff\x2E\x91\xCF\x11",
        b"Creative Voice File",
        b"\x64\xA3\x01\0",
        b"RIFF\0\0\0\0WAVE",
        b"FLV\x01",
        b"DKIF\0\0\x20\0AV01",
        b"\x0B\x77",
        b"\xFF\xD8\xFF",
        b"\x1F\x07\0",
        b"\x12\0",
        b"\0\0\x01\xB3",
    ];
    let mut seed = 11u32;
    for start in starts.into_iter().chain([&b"\0\0\0\x01"[..]]) {
        for extension in ["", "mjpeg", "obu", "h264", "h265"] {
            for _ in 0..8 {
                let mut bytes = start.to_vec();
                for _ in 0..600 {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    bytes.push(if seed >> 30 == 0 {
                        (seed >> 16) as u8
                    } else {
                        (seed >> 28) as u8 & 1
                    });
                }
                let mut old = Cursor::new(&bytes);
                if let Some(new) = rewrap(&mut old, extension) {
                    let mut out = vec![0; new.size().min(1 << 20) as usize];
                    let _ = new.read_at(0, &mut out, &mut old);
                }
            }
        }
    }
}

/// `MAKO_MEDIA_SAMPLES` is a folder of files; those given a new wrapping are written to
/// `MAKO_MEDIA_OUT`, for another program to look at.
#[test]
#[ignore = "reads a folder the caller names"]
fn what_is_rewrapped() {
    let (Ok(from), Ok(to)) = (
        std::env::var("MAKO_MEDIA_SAMPLES"),
        std::env::var("MAKO_MEDIA_OUT"),
    ) else {
        return;
    };
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        let mut old = std::fs::File::open(&path).unwrap();
        let Some(new) = rewrap(&mut old, &extension) else {
            continue;
        };
        let mut out = vec![0; new.size() as usize];
        new.read_at(0, &mut out, &mut old).unwrap();
        let name = path.file_name().unwrap().to_string_lossy();
        let kind = match new.wrapping {
            Wrapping::Wav => "wav",
            Wrapping::Mp3 => "mp3",
            Wrapping::Avi => "raw",
            Wrapping::Matroska => "mkv",
        };
        println!("{name} | {kind} {}", out.len());
        std::fs::write(
            std::path::Path::new(&to).join(format!("{name}.{kind}")),
            out,
        )
        .unwrap();
    }
}
