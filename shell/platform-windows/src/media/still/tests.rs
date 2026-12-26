use super::*;

/// Opens `path` as the window does and draws its first sheet in a window of 1040 by 596.
fn shown(path: &Path) -> Result<(Opened, Option<Tile>), Failure> {
    let wake: WakeCallback = Arc::new(|| {});
    let reader = StillReader::open(path.to_path_buf(), kind_of_file(path), false, wake).unwrap();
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
                    let dots = &tile.bitmap.bgra_premul;
                    let middle = dots[dots.len() / 2 + tile.bitmap.width as usize / 2];
                    format!(
                        "ok {:?} {} of {:?} {}x{} {middle:08X} {:?}{}",
                        opened.shape,
                        opened.sheets.len(),
                        opened.sheets[0],
                        tile.bitmap.width,
                        tile.bitmap.height,
                        tile.through,
                        if opened.moves { " moves" } else { "" },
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
    let reader = StillReader::open(path.clone(), Kind::Picture, false, wake).unwrap();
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
