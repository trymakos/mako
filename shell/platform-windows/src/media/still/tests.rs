use super::*;

/// Opens `path` as the window does and draws its first sheet in a window of 1040 by 596.
fn shown(path: &Path) -> Result<(Opened, Option<Tile>), Failure> {
    let wake: WakeCallback = Arc::new(|| {});
    let reader =
        StillReader::open(path.to_path_buf(), kind_of_file(path), false, false, wake).unwrap();
    let next = || reader.told.recv_timeout(Duration::from_secs(20)).ok();
    match next() {
        Some(Told::Opened(opened)) => {
            let tile = opened.sheets.first().map(|&(w, h)| {
                let by = (1_040.0 / w).min(596.0 / h).min(1.0);
                let whole = (
                    ((w * by).round() as u32).max(1),
                    ((h * by).round() as u32).max(1),
                );
                reader.draw(vec![Want {
                    sheet: 0,
                    whole,
                    part: Part::whole(whole),
                }]);
                match next() {
                    Some(Told::Drawn(tile)) => Some(tile),
                    _ => None,
                }
            });
            Ok((opened, tile.flatten()))
        }
        Some(Told::Failed(why)) => Err(why),
        _ => panic!("nothing was told of {}", path.display()),
    }
}

/// Opens every file of the folder `MAKO_MEDIA_SAMPLES` that is looked at, and tells of each.
#[test]
#[ignore = "needs a folder of files"]
fn what_shows() {
    let folder = std::env::var("MAKO_MEDIA_SAMPLES").unwrap();
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .collect();
    files.sort();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let kind = kind_of_file(&path);
        if !kind.is_still() {
            continue;
        }
        let since = Instant::now();
        let told = match shown(&path) {
            Err(why) => format!("no {why:?}"),
            Ok((opened, tile)) => match (&opened.words, tile) {
                (Some(words), _) => {
                    let first: String = words.body.chars().take(24).collect();
                    format!("ok {} lines {first:?}", words.len())
                }
                (None, Some(tile)) => {
                    let Dots::Here(bitmap) = &tile.dots else {
                        panic!("nobody has the display's card draw it");
                    };
                    let dots = &bitmap.bgra_premul;
                    let middle = dots[dots.len() / 2 + bitmap.width as usize / 2];
                    format!(
                        "ok {:?} {} of {:?} {}x{} {middle:08X} {:?}{}",
                        opened.shape,
                        opened.sheets.len(),
                        opened.sheets[0],
                        bitmap.width,
                        bitmap.height,
                        tile.through,
                        if opened.frames > 0 { " moves" } else { "" },
                    )
                }
                (None, None) => "no: it opened and did not draw".to_string(),
            },
        };
        println!("{name} | {told} | {} ms", since.elapsed().as_millis());
    }
}

#[test]
fn a_file_that_is_not_there_says_so() {
    let missing = std::env::temp_dir().join("mako-no-such-picture.png");
    let why = shown(&missing).err();
    assert!(
        matches!(why, Some(Failure::Other(MediaError::NotFound { .. }))),
        "{why:?}"
    );
}

#[test]
fn a_picture_cut_after_its_head_says_it_did_not_open() {
    // Its head tells four by four dots, and nothing comes after.
    let mut file = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x04\0\0\0\x04\x08\x02\0\0\0".to_vec();
    file.extend([0x26, 0x93, 0x09, 0x29]);
    let path = std::env::temp_dir().join(format!("mako-media-cut-{}.png", std::process::id()));
    std::fs::write(&path, file).unwrap();
    let wake: WakeCallback = Arc::new(|| {});
    let reader = StillReader::open(path.clone(), Kind::Picture, false, false, wake).unwrap();
    let next = || reader.told.recv_timeout(Duration::from_secs(20)).ok();
    let mut told = next();
    if matches!(told, Some(Told::Opened(_))) {
        reader.draw(vec![Want {
            sheet: 0,
            whole: (4, 4),
            part: Part::whole((4, 4)),
        }]);
        told = next();
    }
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(told, Some(Told::Failed(Failure::Other(_)))));
}

#[test]
fn a_picture_read_a_band_at_a_time_is_the_same() {
    let (width, height) = (50u32, 70u32);
    // A bitmap of 32 bits a dot, from its top down.
    let mut file = b"BM".to_vec();
    for number in [
        54 + width * height * 4,
        0,
        54,
        40,
        width,
        height.wrapping_neg(),
    ] {
        file.extend(number.to_le_bytes());
    }
    file.extend([1, 0, 32, 0]);
    file.extend([0; 24]);
    file.extend(
        (0..width * height).flat_map(|i| (i.wrapping_mul(2_654_435_761) >> 8).to_le_bytes()),
    );
    let _com = Com::on_this_thread();
    let wic = Wic::new().unwrap();
    let from = From::Bytes(&file);
    let all = wic.read(from, 0, None).unwrap();
    assert_eq!((all.width, all.height), (width, height));
    let mut dots = Vec::new();
    let mut bands = 0;
    wic.bands(from, 0, 1_000, |(top, of), band| {
        assert_eq!((top * width, of), (dots.len() as u32, height));
        dots.extend(band.pixels);
        bands += 1;
        Some(())
    })
    .unwrap();
    assert_eq!(bands, 5);
    assert!(dots == all.pixels);
}

#[test]
fn each_frame_of_a_gif_on_the_card_is_the_one_that_shows() {
    // Two frames of 2 by 2: all red, then one green dot over it.
    let mut file = b"GIF89a\x02\0\x02\0\x80\0\0".to_vec();
    file.extend([255, 0, 0, 0, 255, 0]);
    file.extend([0x21, 0xF9, 4, 0, 7, 0, 0, 0]);
    file.extend([0x2C, 0, 0, 0, 0, 2, 0, 2, 0, 0, 2, 2, 0x84, 0x51, 0]);
    file.extend([0x21, 0xF9, 4, 0b0000_1000, 0, 0, 0, 0]);
    file.extend([0x2C, 1, 0, 1, 0, 1, 0, 1, 0, 0, 2, 2, 0x4C, 0x01, 0, 0x3B]);
    let gif = Gif::read(file).unwrap();
    if Photo::new((2, 2)).is_none() {
        // Without a card there is nothing to try.
        return;
    }
    let _com = Com::on_this_thread();
    let wic = Wic::new().unwrap();
    let none = Path::new("");
    let mut moves = Moves::new(Film::Gif(gif), (2, 2), 0).unwrap();
    moves.show(&wic, none).unwrap();
    let whole = (6, 6);
    for frame in 0..5 {
        let here = pictures::scaled(&moves.stage.shows, whole, Part::whole(whole)).unwrap();
        for _ in 0..2 {
            let (made, through) = moves.part(whole, Part::whole(whole)).unwrap();
            let (size, there) = made.read();
            assert_eq!((size, through), (whole, Through::No));
            let is_near = |a: u32, b: u32| {
                let bytes = a.to_le_bytes().into_iter().zip(b.to_le_bytes());
                bytes.into_iter().all(|(a, b)| a.abs_diff(b) <= 3)
            };
            let same = here.pixels.iter().zip(&there).all(|(&a, &b)| is_near(a, b));
            assert!(same, "frame {frame}: {there:x?}");
        }
        moves.next(&wic, none);
    }
    // Gone to and not played, a frame is the same, whichever way it is reached.
    let mut seen = Vec::new();
    for to in [1, 0, 1, 0, 9] {
        moves.go_to(to, &wic, none);
        let shows = moves.stage.shows.pixels.clone();
        seen.push((moves.at, shows));
    }
    assert!(seen[0] == seen[2] && seen[1] == seen[3]);
    assert!(seen[0].1 != seen[1].1);
    assert!(seen[4] == seen[0], "past the end is the end");
}
