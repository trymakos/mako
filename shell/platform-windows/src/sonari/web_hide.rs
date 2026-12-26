//! What is hidden in pages: a site's own is kept out of sight from its pages' first moment
//! (`hidden.js`), and a [`Chooser`] has the person choose what goes (`hide_items.js`, in Sonari's own
//! world, where the page's scripts do not reach).

use shell_core::sonari::settings::HiddenItem;

use super::super::page_looks::{give, host_of, take_back};
use super::translate::{own_world, run_in};
use super::*;

const KEEPS: &str = include_str!("hidden.js");
const CHOOSES: &str = include_str!("hide_items.js");

/// What a page says while something in it is being chosen.
#[derive(Clone, Debug, PartialEq)]
pub(in super::super) enum Hiding {
    /// Whether what is under the pointer can go.
    Over(bool),
    /// This goes, or nothing does.
    Gone(Option<HiddenItem>),
    /// It went: the next can go.
    Settled,
}

/// The script that keeps what `set` has of the site of `url` out of sight there.
fn keeps(set: &SonariSettings, url: &str) -> Option<String> {
    let items = set.hidden_at(url);
    let host = host_of(url).filter(|_| !items.is_empty())?;
    Some(format!("{KEEPS}({},{});", serde_json::json!(host), serde_json::json!(items)))
}

/// What a page was given to keep things out of sight, of the site it shows or sets off for.
#[derive(Clone, Debug, Default)]
pub(in super::super) struct Hidden(Rc<RefCell<Option<Kept>>>);

/// The script a page has, and what takes it back.
type Kept = (String, Rc<Given>);

impl Hidden {
    /// `view` sets off for `url`, or is there: it is given what `set` has of that site. True when it
    /// had another.
    pub(super) fn follow(&self, view: &ICoreWebView2, set: &SonariSettings, url: &str) -> bool {
        let js = keeps(set, url);
        let mut given = self.0.borrow_mut();
        if given.as_ref().map(|(js, _)| js) == js.as_ref() {
            return false;
        }
        if let Some((_, old)) = given.take() {
            take_back(view, &old);
        }
        *given = js.map(|js| {
            let new = give(view, String::new(), &js);
            (js, new)
        });
        true
    }

    /// The settings changed: the page that is there follows them at once.
    pub(super) fn changed(&self, view: &ICoreWebView2, set: &SonariSettings, url: &str) {
        if !self.follow(view, set, url) {
            return;
        }
        let js = match (&*self.0.borrow(), host_of(url)) {
            (Some((js, _)), _) => js.clone(),
            (None, Some(host)) => {
                // What the choosing itself took out of sight comes back too.
                let page = view.clone();
                own_world(view, move |context| run_in(&page, context, "globalThis.sonariHide?.back()", |_| {}));
                format!("{KEEPS}({},[]);", serde_json::json!(host))
            }
            (None, None) => return,
        };
        // SAFETY: Runs a script in this thread's page.
        let _ = unsafe { view.ExecuteScript(&HSTRING::from(js), None) };
    }
}

/// Has the person choose what goes from a page: what the pointer is over is marked in it, and what is
/// pressed goes. The page hears nothing of the pointer meanwhile.
#[derive(Clone)]
pub(in super::super) struct Chooser {
    view: ICoreWebView2,
    tell: Rc<dyn Fn(Hiding)>,
    /// Sonari's world in the page, once it is there.
    context: Rc<Cell<Option<i64>>>,
    /// The page was asked what is at a point and has not answered: the last point since waits.
    asked: Rc<Cell<bool>>,
    next: Rc<Cell<Option<(f32, f32)>>>,
    /// What was pressed, or that it ended (and whether what went stays gone), before the page was
    /// ready: a busy one takes a while.
    pressed: Rc<Cell<Option<(f32, f32)>>>,
    ended: Rc<Cell<Option<bool>>>,
}

impl Chooser {
    fn run(&self, call: &str, done: impl FnOnce(serde_json::Value) + 'static) {
        if let Some(context) = self.context.get() {
            run_in(&self.view, context, call, move |answer| {
                let mut answer: serde_json::Value = serde_json::from_str(&answer).unwrap_or_default();
                done(answer.pointer_mut("/result/value").map(serde_json::Value::take).unwrap_or_default());
            });
        }
    }

    /// The pointer is at `(x, y)` of the page, in the screen's pixels.
    pub(in super::super) fn over(&self, x: f32, y: f32) {
        self.next.set(Some((x, y)));
        self.ask();
    }

    fn ask(&self) {
        if self.asked.get() || self.context.get().is_none() {
            return;
        }
        let Some((x, y)) = self.next.take() else {
            return;
        };
        self.asked.set(true);
        let again = self.clone();
        self.run(&format!("sonariHide.over({x},{y})"), move |over| {
            again.asked.set(false);
            (again.tell)(Hiding::Over(over == true));
            again.ask();
        });
    }

    pub(in super::super) fn leave(&self) {
        self.next.set(None);
        self.run("sonariHide.leave()", |_| {});
    }

    /// Marks what is around the one marked, or goes back in to it.
    pub(in super::super) fn step(&self, out: bool) {
        self.run(&format!("sonariHide.step({out})"), |_| {});
    }

    /// What is at `(x, y)` goes, in the dust of how it looks now.
    pub(in super::super) fn take(&self, x: f32, y: f32) {
        self.next.set(None);
        if self.context.get().is_none() {
            return self.pressed.set(Some((x, y)));
        }
        let chooser = self.clone();
        self.run(&format!("sonariHide.over({x},{y});sonariHide.take()"), move |taken| {
            let still = taken["still"] == true;
            let item = serde_json::from_value::<HiddenItem>(taken).ok();
            let none = item.is_none();
            (chooser.tell)(Hiding::Gone(item));
            if none {
                return;
            }
            if still {
                return chooser.go("");
            }
            // Of the window and not of the page's surface, which waits a second for what stands still.
            let shot = serde_json::json!({"format": "jpeg", "quality": 92, "optimizeForSpeed": true, "fromSurface": false}).to_string();
            let going = chooser.clone();
            ask_devtools(&chooser.view, "Page.captureScreenshot", &shot, move |shot| {
                let shot: serde_json::Value = serde_json::from_str(&shot).unwrap_or_default();
                going.go(shot["data"].as_str().unwrap_or_default());
            });
        });
    }

    fn go(&self, picture: &str) {
        let tell = self.tell.clone();
        self.run(&format!("sonariHide.go({})", serde_json::json!(picture)), move |_| tell(Hiding::Settled));
    }

    /// The last that went comes back.
    pub(in super::super) fn undo(&self) {
        self.run("sonariHide.undo()", |_| {});
    }

    /// Ends the choosing: what went stays out of sight, or all of it comes back.
    pub(in super::super) fn end(&self, keep: bool) {
        self.next.set(None);
        self.ended.set(Some(keep));
        self.run(&format!("sonariHide.stop({keep})"), |_| {});
    }
}

impl Web {
    /// Begins to choose what goes from page `id`, marked in the colour `tint`; with no movement when
    /// `still`.
    pub(in super::super) fn choose_hidden(&self, id: u64, tint: u32, still: bool) -> Option<Chooser> {
        let view = self.view(id)?.clone();
        let tell = self.teller_of(id);
        let chooser = Chooser {
            view: view.clone(),
            tell: Rc::new(move |what| tell(Note::Hiding { id, what })),
            context: Rc::default(),
            asked: Rc::default(),
            next: Rc::default(),
            pressed: Rc::default(),
            ended: Rc::default(),
        };
        let begun = chooser.clone();
        own_world(&view.clone(), move |context| {
            let start = format!("{CHOOSES};sonariHide.start('#{:06x}',{still})", tint & 0xFF_FFFF);
            run_in(&view, context, &start, move |_| {
                begun.context.set(Some(context));
                match (begun.ended.get(), begun.pressed.take()) {
                    (Some(keep), _) => begun.end(keep),
                    (None, Some((x, y))) => begun.take(x, y),
                    (None, None) => begun.ask(),
                }
            });
        });
        Some(chooser)
    }

    /// Where `(x, y)` of the window is in the page in front; none out of it, or where something of the
    /// engine's is over it.
    pub(in super::super) fn page_point(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let bounds = self.part_of(self.front.filter(|_| self.shown)?);
        let over = |b: Bounds| b.contains(x as i32, y as i32);
        (over(bounds) && !self.overlay.is_some_and(over)).then_some((x - bounds.x as f32, y - bounds.y as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_given_only_what_was_hidden_in_its_own_site() {
        let mut set = SonariSettings::default();
        let item = HiddenItem { css: "#ad[title=\"a\\\"b\"]".into(), page: Some("/a".into()), one: true, frees: false };
        set.hide_at("https://www.news.example/a", vec![item]);
        assert_eq!(keeps(&set, "https://other.example/"), None);
        assert_eq!(keeps(&set, "sonari://start"), None);
        let js = keeps(&set, "https://www.news.example/b").expect("a script");
        let said = js.strip_prefix(KEEPS).expect("it runs the script");
        // The page itself is asked by the name it has, `www.` and all.
        assert_eq!(said, r##"("www.news.example",[{"css":"#ad[title=\"a\\\"b\"]","one":true,"page":"/a"}]);"##);
    }

    #[test]
    fn what_a_page_says_goes_is_read() {
        let said = r##"{"css":"#ad","page":null,"one":false,"frees":true,"still":false}"##;
        let item: HiddenItem = serde_json::from_str(said).expect("an item");
        assert_eq!(item, HiddenItem { css: "#ad".into(), page: None, one: false, frees: true });
        assert!(serde_json::from_value::<HiddenItem>(serde_json::Value::Null).is_err(), "nothing was there");
    }
}
