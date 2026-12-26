//! The notices about cookies that pages put up, closed by themselves (`consent.js`): refused where
//! they let one, and only kept out of sight where they do not. Never accepted.

use super::super::page_looks::{give, take_back};
use super::*;

const SCRIPT: &str = include_str!("consent.js");

/// What became of a page's notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Closed {
    Refused,
    /// It let one only accept: it was not answered.
    Hidden,
}

fn script(on: bool) -> String {
    format!("{SCRIPT}({on});")
}

/// What `answer` of the page says became of its notice.
fn told(answer: &str) -> Option<Closed> {
    match answer.trim_matches('"') {
        "refused" => Some(Closed::Refused),
        "hidden" => Some(Closed::Hidden),
        _ => None,
    }
}

/// What a page was given to close its notices.
#[derive(Clone, Debug, Default)]
pub(in super::super) struct Consent(Rc<RefCell<Option<Rc<Given>>>>);

impl Consent {
    /// `view` sets off for `url`, or is there. True when that changes what is done with its notices.
    pub(super) fn follow(&self, view: &ICoreWebView2, set: &SonariSettings, url: &str) -> bool {
        let on = set.closes_notices(url);
        let mut given = self.0.borrow_mut();
        if given.is_some() == on {
            return false;
        }
        if let Some(old) = given.take() {
            take_back(view, &old);
        }
        *given = on.then(|| give(view, String::new(), &script(true)));
        true
    }

    /// The settings changed: the page that is there follows them at once.
    pub(super) fn changed(&self, view: &ICoreWebView2, set: &SonariSettings, url: &str) {
        if self.follow(view, set, url) {
            // SAFETY: Runs a script in this thread's page.
            let _ = unsafe { view.ExecuteScript(&HSTRING::from(script(self.0.borrow().is_some())), None) };
        }
    }
}

impl Web {
    /// Asks page `id` what became of its notice.
    pub(in super::super) fn ask_notice(&self, id: u64) {
        let Some(view) = self.view(id) else {
            return;
        };
        let tell = self.teller_of(id);
        let handler = webview2_com::ExecuteScriptCompletedHandler::create(Box::new(move |_, answer| {
            if let Some(closed) = told(&answer) {
                tell(Note::Consent { id, closed });
            }
            Ok(())
        }));
        // SAFETY: Runs a script in this thread's page.
        let _ = unsafe { view.ExecuteScript(&HSTRING::from("window[Symbol.for('sonari.consent')]?.done"), &handler) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_says_what_became_of_its_notice() {
        assert_eq!(told("\"refused\""), Some(Closed::Refused));
        assert_eq!(told("\"hidden\""), Some(Closed::Hidden));
        for nothing in ["null", "", "\"accepted\""] {
            assert_eq!(told(nothing), None);
        }
        assert!(script(true).ends_with("(true);") && script(false).ends_with("(false);"));
    }
}
