use super::*;

fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = name.to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out.resize(out.len().next_multiple_of(2), 0);
    out
}

fn list(name: &[u8; 4], parts: &[Vec<u8>]) -> Vec<u8> {
    let mut body = name.to_vec();
    parts.iter().for_each(|p| body.extend(p));
    chunk(b"LIST", &body)
}

fn longs(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// One instrument for every key: a square wave of 441 Hz at the key 69, that goes round.
fn small_bank(is_drums: bool) -> Vec<u8> {
    let samples: Vec<u8> = (0..100)
        .flat_map(|i| (if i < 50 { 16_000i16 } else { -16_000 }).to_le_bytes())
        .collect();
    let format: Vec<u8> = [1u16, 1, 44_100, 0, 34_464, 1, 2, 16]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let wave = list(
        b"wave",
        &[chunk(b"fmt ", &format), chunk(b"data", &samples)],
    );
    let tuned = longs(&[20, 69, 0, 0, 1, 16, 0, 0, 100]);
    let region = list(
        b"rgn ",
        &[
            chunk(b"rgnh", &longs(&[127 << 16, 127 << 16, 0])),
            chunk(b"wsmp", &tuned),
            chunk(b"wlnk", &longs(&[0, 1, 0])),
        ],
    );
    let bank = if is_drums { 1 << 31 } else { 0 };
    let instrument = list(
        b"ins ",
        &[
            chunk(b"insh", &longs(&[1, bank, 0])),
            list(b"lrgn", &[region]),
        ],
    );
    let mut body = b"DLS ".to_vec();
    body.extend(list(b"lins", &[instrument]));
    body.extend(chunk(b"ptbl", &longs(&[8, 1, 0])));
    body.extend(list(b"wvpl", &[wave]));
    chunk(b"RIFF", &body)
}

/// At the tempo it begins with, 480 ticks are half a second.
fn midi(track: &[u8]) -> Vec<u8> {
    let mut out = b"MThd\0\0\0\x06\0\0\0\x01\x01\xE0MTrk".to_vec();
    out.extend((track.len() as u32).to_be_bytes());
    out.extend(track);
    out
}

/// Half a second of nothing, one second of the key 69 and the end.
const ONE_NOTE: &[u8] = &[
    0x83, 0x60, 0x90, 69, 127, 0x87, 0x40, 69, 0, 0, 0xFF, 0x2F, 0,
];

fn heard(song: &mut Song, from: u64, frames: usize) -> Vec<i16> {
    let mut out = vec![0; frames * 4];
    assert_eq!(song.read_at(HEAD + from * 4, &mut out), out.len());
    out.as_chunks::<4>().0.iter()
        .map(|v| i16::from_le_bytes([v[0], v[1]]))
        .collect()
}

#[test]
fn a_note_sounds_when_it_is_struck_at_its_pitch_and_until_it_is_let_go() {
    let mut song = Song::new(&midi(ONE_NOTE), small_bank(false)).unwrap();
    assert_eq!(song.size(), HEAD + (44_100 * 3 / 2 + TAIL) * 4);
    let mut head = [0; 12];
    song.read_at(0, &mut head);
    assert_eq!((&head[..4], &head[8..]), (&b"RIFF"[..], &b"WAVE"[..]));

    assert!(heard(&mut song, 0, 22_050).iter().all(|v| *v == 0));
    let sound = heard(&mut song, 22_050, 44_100);
    assert!(sound.iter().any(|v| v.abs() > 1_000));
    let rises = sound.windows(2).filter(|v| v[0] < 0 && v[1] >= 0).count();
    assert!((439..=442).contains(&rises), "{rises}");
    let after = heard(&mut song, 22_050 + 44_100 + 2_205, 4_410);
    assert!(after.iter().all(|v| *v == 0));
}

#[test]
fn a_place_sounds_alike_when_it_is_jumped_to() {
    let track = [
        &[0, 0xE0, 0, 0x50, 0, 0x90, 60, 90, 0x87, 0x40, 64, 90][..],
        ONE_NOTE,
    ]
    .concat();
    let mut on = Song::new(&midi(&track), small_bank(false)).unwrap();
    let whole = heard(&mut on, 0, 80_000);
    let mut jumped = Song::new(&midi(&track), small_bank(false)).unwrap();
    for from in [60_000, 10_000, 45_000] {
        let part = heard(&mut jumped, from, 5_000);
        let far = part
            .iter()
            .zip(&whole[from as usize..])
            .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs());
        // The edge of the square may be a sample away.
        assert!(far.filter(|d| *d > 200).count() < 200, "{from}");
    }
}

#[test]
fn the_tempo_changes_where_it_says() {
    // A quarter at 120, then one at 60 to the minute.
    let track = [
        0x83, 0x60, 0xFF, 0x51, 3, 0x0F, 0x42, 0x40, 0x83, 0x60, 0x90, 69, 127, 0, 0xFF, 0x2F, 0,
    ];
    let (events, end) = notes::read(&midi(&track), 1_000).unwrap();
    assert_eq!((events.len(), events[0].at, end), (1, 1_500, 1_500));
}

#[test]
fn drums_come_from_their_kits() {
    let struck = |channel: u8| midi(&[0, 0x90 | channel, 69, 127, 0x87, 0x40, 0xFF, 0x2F, 0]);
    let mut drums = Song::new(&struck(9), small_bank(true)).unwrap();
    assert!(heard(&mut drums, 0, 4_000).iter().any(|v| *v != 0));
}

#[test]
fn what_is_broken_opens_nothing_and_breaks_nothing() {
    let (whole, bank) = (midi(ONE_NOTE), small_bank(false));
    assert!(Song::new(b"MThd", bank.clone()).is_none());
    assert!(Song::new(&midi(&[0, 0xFF, 0x2F, 0]), bank.clone()).is_none());
    for cut in 0..whole.len() {
        let _ = Song::new(&whole[..cut], bank.clone());
    }
    for cut in 0..bank.len() {
        if let Some(mut song) = Song::new(&whole, bank[..cut].to_vec()) {
            heard(&mut song, 22_050, 200);
        }
    }
}

/// Writes the song `MAKO_SONG`, on the instruments of `MAKO_BANK`, to the sound `MAKO_SOUND`.
#[test]
#[ignore = "asks for files of its own"]
fn what_a_song_sounds_like() {
    let file = |name: &str| std::env::var_os(name).unwrap();
    let read = |name: &str| std::fs::read(file(name)).unwrap();
    let mut song = Song::new(&read("MAKO_SONG"), read("MAKO_BANK")).unwrap();
    let mut out = vec![0; song.size() as usize];
    let from = std::time::Instant::now();
    assert_eq!(song.read_at(0, &mut out), out.len());
    println!("all of it in {:?}", from.elapsed());
    let from = std::time::Instant::now();
    let mut some = [0; 4];
    song.read_at(HEAD, &mut some);
    song.read_at(song.size() - 4, &mut some);
    println!("to its end in {:?}", from.elapsed());
    std::fs::write(file("MAKO_SOUND"), out).unwrap();
}
