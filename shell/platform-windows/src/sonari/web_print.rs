//! Prints a page for the sheet: into a PDF that is only in memory, which the preview and a file are
//! made of, or on a printer. The engine does one of them at a time.

use shell_core::sonari::printing::{MARGIN, Sides};
use webview2_com::{ExecuteScriptCompletedHandler, PrintCompletedHandler, PrintToPdfStreamCompletedHandler};

use super::super::dialogs::Reply;
use super::super::image;
use super::super::print_choice::Job;
use super::super::print_printers::Sent;
use super::*;

/// What `window.print()` is in every page, and when a page hears that it is printed.
const PAGE_SCRIPT: &str = include_str!("print_page.js");

/// What came of it.
pub(in super::super) enum Came {
    Pdf(Option<Vec<u8>>),
    Sent(Sent),
}

pub(super) fn give(view: &ICoreWebView2) {
    // SAFETY: A script for the documents of this thread's page.
    let _ = unsafe {
        view.AddScriptToExecuteOnDocumentCreated(
            &HSTRING::from(PAGE_SCRIPT),
            &webview2_com::AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))),
        )
    };
}

/// What page `id` said, if it is that it wants to be printed.
pub(super) fn note(id: u64, message: &str) -> Option<Note> {
    (message == r#"{"sonari":"print"}"#).then_some(Note::PrintAsked { id })
}

impl Web {
    /// Page `id` hears that it is printed, and then nothing until [`Self::print_ends`].
    pub(in super::super) fn print_begins(&self, id: u64) {
        self.tell_print(id, "sonari-print-begins");
    }

    pub(in super::super) fn print_ends(&self, id: u64) {
        self.tell_print(id, "sonari-print-ends");
    }

    fn tell_print(&self, id: u64, what: &str) {
        if let Some(view) = self.view(id) {
            // SAFETY: Runs a script in this thread's page.
            let _ = unsafe { view.ExecuteScript(&HSTRING::from(format!(r#"dispatchEvent(new Event("{what}"))"#)), None) };
        }
    }

    /// Makes `job` of page `id`, a PDF where it names no printer.
    pub(in super::super) fn print_job(&self, id: u64, job: &Job, reply: &Reply<Came>) {
        let (reply, wake) = (reply.clone(), self.wake);
        let pdf = job.printer.is_empty();
        let failed = move || if pdf { Came::Pdf(None) } else { Came::Sent(Sent::Failed) };
        let say = move |came: Came| {
            reply.set(came);
            wake.wake();
        };
        let (Some(view), Some(environment)) = (self.view(id).and_then(|view| view.cast::<ICoreWebView2_16>().ok()), self.environment.clone()) else {
            return say(failed());
        };
        let Ok(set) = settings(&environment, job) else {
            return say(failed());
        };
        let (page, unheard) = (view.clone(), say.clone());
        // What the page was told before this is heard first.
        let heard = ExecuteScriptCompletedHandler::create(Box::new(move |_, _| {
            let otherwise = say.clone();
            // SAFETY: Prints this thread's page; what comes of it comes back on this thread.
            let begun = unsafe {
                if pdf {
                    let done = PrintToPdfStreamCompletedHandler::create(Box::new(move |result, stream| {
                        let bytes = result.ok().and(stream).and_then(|stream| image::bytes_of(&image::from_wv(&stream)?));
                        say(Came::Pdf(bytes.filter(|bytes| !bytes.is_empty())));
                        Ok(())
                    }));
                    view.PrintToPdfStream(&set, &done)
                } else {
                    let done = PrintCompletedHandler::create(Box::new(move |result, status| {
                        say(Came::Sent(match (result, status) {
                            (Ok(()), COREWEBVIEW2_PRINT_STATUS_SUCCEEDED) => Sent::Done,
                            (_, COREWEBVIEW2_PRINT_STATUS_PRINTER_UNAVAILABLE) => Sent::Unavailable,
                            _ => Sent::Failed,
                        }));
                        Ok(())
                    }));
                    view.Print(&set, &done)
                }
            };
            if begun.is_err() {
                otherwise(failed());
            }
            Ok(())
        }));
        // SAFETY: Runs a script in this thread's page, which does nothing.
        if unsafe { page.ExecuteScript(windows_core_wv::w!("0"), &heard) }.is_err() {
            unheard(failed());
        }
    }
}

fn settings(environment: &ICoreWebView2Environment, job: &Job) -> windows_core_wv::Result<ICoreWebView2PrintSettings> {
    let set = &job.set;
    let (width, height) = job.paper.inches();
    // SAFETY: This thread's engine makes the settings, which are set here.
    unsafe {
        let page = environment.cast::<ICoreWebView2Environment6>()?.CreatePrintSettings()?;
        page.SetOrientation(if set.landscape { COREWEBVIEW2_PRINT_ORIENTATION_LANDSCAPE } else { COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT })?;
        page.SetPageWidth(width)?;
        page.SetPageHeight(height)?;
        page.SetMarginTop(MARGIN)?;
        page.SetMarginBottom(MARGIN)?;
        page.SetMarginLeft(MARGIN)?;
        page.SetMarginRight(MARGIN)?;
        page.SetScaleFactor(f64::from(set.scale) / 100.0)?;
        page.SetShouldPrintBackgrounds(job.backgrounds)?;
        page.SetShouldPrintHeaderAndFooter(job.headers)?;
        let paper = page.cast::<ICoreWebView2PrintSettings2>()?;
        paper.SetPageRanges(&HSTRING::from(&job.pages))?;
        paper.SetPagesPerSide(i32::from(set.per_sheet))?;
        if !job.printer.is_empty() {
            paper.SetPrinterName(&HSTRING::from(&job.printer))?;
            paper.SetMediaSize(COREWEBVIEW2_PRINT_MEDIA_SIZE_CUSTOM)?;
            paper.SetCopies(i32::from(set.copies))?;
            paper.SetCollation(if set.collate { COREWEBVIEW2_PRINT_COLLATION_COLLATED } else { COREWEBVIEW2_PRINT_COLLATION_UNCOLLATED })?;
            paper.SetColorMode(if set.colour { COREWEBVIEW2_PRINT_COLOR_MODE_COLOR } else { COREWEBVIEW2_PRINT_COLOR_MODE_GRAYSCALE })?;
            // The edge a book is bound by is the paper's long one, unless the page lies on its side.
            paper.SetDuplex(match set.sides {
                Sides::One => COREWEBVIEW2_PRINT_DUPLEX_ONE_SIDED,
                Sides::Book if !set.landscape => COREWEBVIEW2_PRINT_DUPLEX_TWO_SIDED_LONG_EDGE,
                Sides::Notepad if set.landscape => COREWEBVIEW2_PRINT_DUPLEX_TWO_SIDED_LONG_EDGE,
                Sides::Book | Sides::Notepad => COREWEBVIEW2_PRINT_DUPLEX_TWO_SIDED_SHORT_EDGE,
            })?;
        }
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_very_words_of_the_script_ask_for_it() {
        assert!(matches!(note(7, r#"{"sonari":"print"}"#), Some(Note::PrintAsked { id: 7 })));
        assert!(note(7, r#"{"sonari":"print","more":1}"#).is_none());
        assert!(note(7, r#""print""#).is_none());
    }
}
