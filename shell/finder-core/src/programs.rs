//! The programs that open a kind of file.

use std::ops::Deref;

/// The programs that open a kind of file, by name, the usual one first. A kind nobody chose one for has
/// no usual one: for it a double click has Windows ask.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Programs {
    names: Vec<String>,
    has_usual: bool,
}

impl Programs {
    pub fn new(usual: Option<String>, others: impl IntoIterator<Item = String>) -> Self {
        let has_usual = usual.is_some();
        let mut names: Vec<String> = usual.into_iter().collect();
        for name in others {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        Self { names, has_usual }
    }

    /// The one that a double click opens such files with.
    pub fn usual(&self) -> Option<&String> {
        self.names.first().filter(|_| self.has_usual)
    }

    /// Whether the one at `at` is that.
    pub const fn is_usual(&self, at: usize) -> bool {
        self.has_usual && at == 0
    }
}

impl Deref for Programs {
    type Target = [String];

    fn deref(&self) -> &[String] {
        &self.names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_is_the_usual_one_only_where_there_is_one() {
        let names = ["Paint".to_string(), "Photos".to_string()];
        let some = Programs::new(Some("Photos".into()), names.clone());
        assert_eq!(some[..], ["Photos".to_string(), "Paint".to_string()]);
        assert_eq!(some.usual().map(String::as_str), Some("Photos"));
        assert!(some.is_usual(0) && !some.is_usual(1));
        let none = Programs::new(None, names);
        assert!(none.usual().is_none() && !none.is_usual(0) && none.len() == 2);
        assert!(Programs::default().usual().is_none());
    }
}
