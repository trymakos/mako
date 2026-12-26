//! Makes the font by hand, to look at it: `make <noto-3d.ttf> <letters.ttf> <to.ttf>`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut paths = std::env::args_os().skip(1);
    let (Some(noto), Some(letters), Some(to)) = (paths.next(), paths.next(), paths.next()) else {
        return Err("make <noto-3d.ttf> <letters.ttf> <to.ttf>".into());
    };
    let started = std::time::Instant::now();
    let font = emoji_font::make(&std::fs::read(noto)?, &std::fs::read(letters)?)?;
    println!("{} bytes in {:?}", font.len(), started.elapsed());
    std::fs::write(to, font)?;
    Ok(())
}
