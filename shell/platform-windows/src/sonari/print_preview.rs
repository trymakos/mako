//! The pages of the print sheet's preview: the PDF the engine made of the page, drawn by Windows a
//! page at a time on a thread of their own. They are never in a file.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use shell_core::IconBitmap;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use crate::app_window::AppWakeHandle;

/// So many pages are measured; those after them are taken to be as the first.
const MOST_MEASURED: u32 = 400;
/// The pictures kept, past which those out of sight go.
const MOST_KEPT: usize = 24;
/// The widest a page is drawn, in pixels.
const WIDEST: u32 = 1400;

/// A page as it is asked for: its number counted from 1, how wide, and whether without its colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Want {
    pub page: u32,
    pub wide: u32,
    pub grey: bool,
}

enum Order {
    Read(u64, Vec<u8>),
    Draw(u64, Want),
}

/// What the thread hands over, of the PDF of so many.
enum News {
    /// The size of each page, in the PDF's points.
    Sizes(u64, Vec<(f32, f32)>),
    Page(u64, Want, Option<IconBitmap>),
}

/// The preview as far as it came.
pub(super) struct Preview {
    orders: Sender<Order>,
    news: Arc<Mutex<Vec<News>>>,
    /// The PDF read last, of those handed over.
    run: u64,
    /// The pages of the one shown.
    pub sizes: Vec<(f32, f32)>,
    pictures: HashMap<Want, Option<IconBitmap>>,
    /// Those of the one before, until the new ones are there.
    before: HashMap<Want, Option<IconBitmap>>,
    asked: Vec<Want>,
    /// The last one could not be read.
    pub broken: bool,
}

impl Preview {
    pub(super) fn new(wake: AppWakeHandle) -> Self {
        let (orders, comes) = channel();
        let news: Arc<Mutex<Vec<News>>> = Arc::default();
        let tell = news.clone();
        let _ = std::thread::Builder::new().name("sonari-print-pages".into()).spawn(move || {
            // SAFETY: Paired with the `CoUninitialize` below, on this thread.
            let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            draw_pages(&comes, &|what| {
                if let Ok(mut news) = tell.lock() {
                    news.push(what);
                }
                wake.wake();
            });
            if ready {
                // SAFETY: As above; what was made here is gone by now.
                unsafe { CoUninitialize() };
            }
        });
        Self { orders, news, run: 0, sizes: Vec::new(), pictures: HashMap::new(), before: HashMap::new(), asked: Vec::new(), broken: false }
    }

    /// A new PDF takes the place of the one shown, whose pages stay in sight until it is read.
    pub(super) fn read(&mut self, pdf: Vec<u8>) {
        self.run += 1;
        let _ = self.orders.send(Order::Read(self.run, pdf));
    }

    /// Takes what came. Whether the sheet looks another way for it.
    pub(super) fn hear(&mut self) -> bool {
        let Ok(news) = self.news.lock().map(|mut news| std::mem::take(&mut *news)) else {
            return false;
        };
        let mut changed = false;
        for what in news {
            match what {
                News::Sizes(run, sizes) if run == self.run => {
                    self.broken = sizes.is_empty();
                    if !self.broken {
                        self.sizes = sizes;
                    }
                    let old = std::mem::take(&mut self.pictures);
                    if !old.is_empty() {
                        self.before = old;
                    }
                    self.asked.clear();
                    changed = true;
                }
                News::Page(run, want, picture) if run == self.run => {
                    self.asked.retain(|asked| *asked != want);
                    self.pictures.insert(want, picture);
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }

    /// Asks for what of `wants` is not there, and lets go of what is far from it.
    pub(super) fn want(&mut self, wants: &[Want]) {
        if self.sizes.is_empty() || self.broken {
            return;
        }
        for want in wants {
            if !self.pictures.contains_key(want) && !self.asked.contains(want) {
                self.asked.push(*want);
                let _ = self.orders.send(Order::Draw(self.run, *want));
            }
        }
        if self.pictures.len() > MOST_KEPT {
            self.pictures.retain(|want, _| wants.contains(want));
        }
        if wants.iter().all(|want| self.pictures.contains_key(want)) {
            self.before.clear();
        }
    }

    /// The picture of a page; that of the PDF before, or with the colours it had, until it is there.
    pub(super) fn picture(&self, want: Want) -> Option<&IconBitmap> {
        let of = |held: &'_ HashMap<Want, Option<IconBitmap>>| -> Option<Want> {
            held.iter().filter(|(other, picture)| other.page == want.page && picture.is_some()).map(|(other, _)| *other).min_by_key(|other| (other.grey != want.grey, other.wide.abs_diff(want.wide)))
        };
        if let Some(Some(picture)) = self.pictures.get(&want) {
            return Some(picture);
        }
        [&self.pictures, &self.before].into_iter().find_map(|held| held.get(&of(held)?)?.as_ref())
    }
}

/// Draws what is asked for until nobody asks any more.
fn draw_pages(comes: &Receiver<Order>, tell: &dyn Fn(News)) {
    let mut open: Option<(u64, PdfDocument)> = None;
    while let Ok(first) = comes.recv() {
        // Of what waits, only what is about the last PDF is worth doing.
        let mut waiting = vec![first];
        waiting.extend(comes.try_iter());
        if let Some(last) = waiting.iter().rposition(|order| matches!(order, Order::Read(..))) {
            waiting.drain(..last);
        }
        for order in waiting {
            match order {
                Order::Read(run, pdf) => {
                    open = document(&pdf).map(|read| (run, read));
                    tell(News::Sizes(run, open.as_ref().map(|(_, read)| sizes(read)).unwrap_or_default()));
                }
                Order::Draw(run, want) => {
                    if let Some((_, read)) = open.as_ref().filter(|(at, _)| *at == run) {
                        tell(News::Page(run, want, page(read, want)));
                    }
                }
            }
        }
    }
}

fn document(pdf: &[u8]) -> Option<PdfDocument> {
    let stream = InMemoryRandomAccessStream::new().ok()?;
    let writer = DataWriter::CreateDataWriter(&stream).ok()?;
    writer.WriteBytes(pdf).ok()?;
    writer.StoreAsync().ok()?.join().ok()?;
    // Dropped with it the writer would close the stream.
    writer.DetachStream().ok()?;
    stream.Seek(0).ok()?;
    PdfDocument::LoadFromStreamAsync(&stream).ok()?.join().ok()
}

fn sizes(read: &PdfDocument) -> Vec<(f32, f32)> {
    let count = read.PageCount().unwrap_or(0);
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(count as usize);
    for n in 0..count {
        let first = out.first().copied();
        let size = if n < MOST_MEASURED { read.GetPage(n).and_then(|page| page.Size()).ok().map(|size| (size.Width, size.Height)) } else { first };
        out.push(size.filter(|(wide, tall)| *wide > 0.0 && *tall > 0.0).or(first).unwrap_or((210.0, 297.0)));
    }
    out
}

fn page(read: &PdfDocument, want: Want) -> Option<IconBitmap> {
    let page = read.GetPage(want.page.checked_sub(1)?).ok()?;
    let size = page.Size().ok()?;
    let wide = want.wide.clamp(8, WIDEST);
    let tall = ((wide as f32 * size.Height / size.Width.max(1.0)).round() as u32).clamp(8, WIDEST * 4);
    let options = PdfPageRenderOptions::new().ok()?;
    options.SetDestinationWidth(wide).ok()?;
    options.SetDestinationHeight(tall).ok()?;
    options.SetBackgroundColor(windows::UI::Color { A: 255, R: 255, G: 255, B: 255 }).ok()?;
    let stream = InMemoryRandomAccessStream::new().ok()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options).ok()?.join().ok()?;
    let bytes = u32::try_from(stream.Size().ok()?).ok().filter(|bytes| *bytes > 0)?;
    stream.Seek(0).ok()?;
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let held = reader.LoadAsync(bytes).ok()?.join().ok()?;
    let mut picture = vec![0u8; held as usize];
    reader.ReadBytes(&mut picture).ok()?;
    let mut picture = crate::finder_fs::decode_wic_bytes_scaled(&picture, wide, tall).ok()?;
    if want.grey {
        picture.bgra_premul.iter_mut().for_each(|pixel| *pixel = grey(*pixel));
    }
    Some(picture)
}

/// A pixel as a printer with black alone has it.
fn grey(argb: u32) -> u32 {
    let of = |shift: u32| f32::from((argb >> shift) as u8);
    let light = (of(16) * 0.2126 + of(8) * 0.7152 + of(0) * 0.0722).round() as u32;
    argb & 0xFF00_0000 | light << 16 | light << 8 | light
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A PDF of `count` empty pages of A4, each with a grey box, written by hand.
    pub(in super::super) fn blank(count: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut places = Vec::new();
        let mut put = |out: &mut Vec<u8>, body: String| {
            places.push(out.len());
            let n = places.len();
            out.extend(format!("{n} 0 obj\n{body}\nendobj\n").into_bytes());
        };
        put(&mut out, "<</Type/Catalog/Pages 2 0 R>>".into());
        let kids: Vec<String> = (0..count).map(|n| format!("{} 0 R", 4 + n)).collect();
        put(&mut out, format!("<</Type/Pages/Count {count}/Kids[{}]>>", kids.join(" ")));
        let draw = "1 0 0 rg 0 421 297 421 re f";
        put(&mut out, format!("<</Length {}>>\nstream\n{draw}\nendstream", draw.len()));
        for _ in 0..count {
            put(&mut out, "<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 3 0 R>>".into());
        }
        let at = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", places.len() + 1).into_bytes());
        for place in &places {
            out.extend(format!("{place:010} 00000 n \n").into_bytes());
        }
        out.extend(format!("trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{at}\n%%EOF", places.len() + 1).into_bytes());
        out
    }

    fn said(orders: Vec<Order>) -> Vec<News> {
        let (send, comes) = channel();
        for order in orders {
            send.send(order).unwrap();
        }
        drop(send);
        let out = Mutex::new(Vec::new());
        draw_pages(&comes, &|what| out.lock().unwrap().push(what));
        out.into_inner().unwrap()
    }

    #[test]
    fn every_page_is_counted_and_drawn_with_or_without_its_colours() {
        let want = Want { page: 2, wide: 100, grey: false };
        let news = said(vec![Order::Read(1, blank(3)), Order::Draw(1, want), Order::Draw(1, Want { grey: true, ..want })]);
        let News::Sizes(1, sizes) = &news[0] else { panic!("the sizes come first") };
        assert_eq!(sizes.len(), 3);
        assert!((sizes[0].1 / sizes[0].0 - 842.0 / 595.0).abs() < 0.01);
        let picture = |n: usize| match &news[n] {
            News::Page(1, _, Some(picture)) => picture.clone(),
            _ => panic!("no picture"),
        };
        let red = picture(1);
        assert_eq!((red.width, red.height), (100, 142));
        // The box is on the left of the upper half.
        assert_eq!(red.bgra_premul[20 * 100 + 20], 0xFFFF_0000);
        assert_eq!(red.bgra_premul[20 * 100 + 80], 0xFFFF_FFFF);
        let plain = picture(2).bgra_premul[20 * 100 + 20];
        assert_eq!(plain, 0xFF36_3636);
    }

    #[test]
    fn of_two_that_wait_only_the_last_is_read() {
        let want = Want { page: 1, wide: 40, grey: false };
        let news = said(vec![Order::Read(1, blank(1)), Order::Draw(1, want), Order::Read(2, blank(2)), Order::Draw(2, want)]);
        assert_eq!(news.len(), 2);
        assert!(matches!(&news[0], News::Sizes(2, sizes) if sizes.len() == 2));
        assert!(matches!(&news[1], News::Page(2, _, Some(_))));
    }

    #[test]
    fn what_is_no_pdf_is_told_and_does_not_end_the_thread() {
        let news = said(vec![Order::Read(1, b"no pdf at all".to_vec())]);
        assert!(matches!(&news[0], News::Sizes(1, sizes) if sizes.is_empty()));
    }
}
