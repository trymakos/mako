//! The page's side of reading out loud: what there is to read in the Reader, and the word that is said
//! marked in it. The script is `reader.js`'s, in Sonari's own world.

use std::cell::Cell;
use std::rc::Rc;

use serde_json::Value;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;

use super::translate::{own_world, run_in};
use super::{Note, Web};

/// What the Reader says there is to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) struct Text {
    /// The language the page says that it is in.
    pub lang: String,
    /// The first paragraph in view.
    pub at: usize,
    pub blocks: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) enum Aloud {
    /// All of it; none when the Reader is not there.
    Text(Option<Text>),
    /// Some that come later say something else now.
    Changed(Vec<(usize, String)>),
}

/// The page something is read from.
pub(in super::super) struct Read {
    view: ICoreWebView2,
    context: Rc<Cell<Option<i64>>>,
    tell: Rc<dyn Fn(Aloud)>,
}

/// What the page answered with.
fn answer(said: &str) -> Value {
    serde_json::from_str::<Value>(said).map(|mut said| said["result"]["value"].take()).unwrap_or_default()
}

fn text_in(said: &str) -> Option<Text> {
    let said = answer(said);
    let blocks = said["blocks"].as_array()?.iter().map(|text| text.as_str().unwrap_or_default().to_string()).collect();
    Some(Text { lang: said["lang"].as_str().unwrap_or_default().to_string(), at: said["at"].as_u64()? as usize, blocks })
}

fn changes_in(said: &str) -> Vec<(usize, String)> {
    let one = |pair: &Value| Some((pair[0].as_u64()? as usize, pair[1].as_str()?.to_string()));
    answer(said).as_array().into_iter().flatten().filter_map(one).collect()
}

impl Read {
    fn run(&self, call: &str, done: impl FnOnce(String) + 'static) {
        if let Some(context) = self.context.get() {
            run_in(&self.view, context, call, done);
        }
    }

    /// Marks the word from `from` to `to` of the paragraph `block`.
    pub(in super::super) fn said(&self, block: usize, (from, to): (u32, u32)) {
        let tell = self.tell.clone();
        self.run(&format!("sonariReader.said({block},{from},{to})"), move |said| {
            let changed = changes_in(&said);
            if !changed.is_empty() {
                tell(Aloud::Changed(changed));
            }
        });
    }
}

impl Drop for Read {
    fn drop(&mut self) {
        self.run("sonariReader.hush()", |_| {});
    }
}

impl Web {
    /// Asks the Reader of page `id` what there is to read; the answer comes as [`Note::Aloud`].
    pub(in super::super) fn read_aloud(&self, id: u64) -> Option<Read> {
        let view = self.view(id)?.clone();
        let tell = self.teller_of(id);
        let read = Read { view: view.clone(), context: Rc::default(), tell: Rc::new(move |what| tell(Note::Aloud { id, what })) };
        let (context, tell) = (read.context.clone(), read.tell.clone());
        own_world(&view.clone(), move |own| {
            context.set(Some(own));
            run_in(&view, own, "sonariReader.listen()", move |said| tell(Aloud::Text(text_in(&said))));
        });
        Some(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_page_answers_is_read() {
        let said = r#"{"result":{"type":"object","value":{"lang":"pt-BR","at":1,"blocks":["Um","Dois"]}}}"#;
        assert_eq!(text_in(said), Some(Text { lang: "pt-BR".into(), at: 1, blocks: vec!["Um".into(), "Dois".into()] }));
        assert_eq!(text_in(r#"{"result":{"type":"object","subtype":"null","value":null}}"#), None);
        assert_eq!(changes_in(r#"{"result":{"value":[[3,"Three"],["x"]]}}"#), [(3, "Three".to_string())]);
        assert_eq!((text_in("no"), changes_in("no").len()), (None, 0));
    }
}
