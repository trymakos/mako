//! macOS-style color tags persisted in `%APPDATA%\MakoShell\finder_tags.json`, and what else is
//! known of a file by its place alone: its comments and the program it opens with.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use shell_core::CoreError;
use shell_core::i18n::finder_strings;

/// The seven classic macOS Finder sidebar tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TagColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Gray,
}

impl TagColor {
    pub const ALL: [Self; 7] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Blue,
        Self::Purple,
        Self::Gray,
    ];

    /// The tag's name, in the language this process speaks.
    pub fn label(self) -> &'static str {
        let t = finder_strings();
        match self {
            Self::Red => t.red,
            Self::Orange => t.orange,
            Self::Yellow => t.yellow,
            Self::Green => t.green,
            Self::Blue => t.blue,
            Self::Purple => t.purple,
            Self::Gray => t.gray,
        }
    }

    /// Vibrant macOS dark/light indicator color (`0xFF_RRGGBB`).
    pub const fn argb(self) -> u32 {
        match self {
            Self::Red => 0xFF_FF453A,
            Self::Orange => 0xFF_FF9F0A,
            Self::Yellow => 0xFF_FFD60A,
            Self::Green => 0xFF_30D158,
            Self::Blue => 0xFF_0A84FF,
            Self::Purple => 0xFF_BF5AF2,
            Self::Gray => 0xFF_8E8E93,
        }
    }

    /// The same colour with no alpha (`0xRRGGBB`), as a menu's dot takes it.
    pub const fn rgb(self) -> u32 {
        self.argb() & 0xFF_FFFF
    }
}

/// Persistent mapping from normalized filesystem paths to assigned macOS `TagColor`s.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TagStore {
    #[serde(default = "default_tags_version")]
    pub version: u32,
    #[serde(default)]
    entries: HashMap<String, Vec<TagColor>>,
    /// Original display path preserved for Tag view listing on case-preserving filesystems.
    #[serde(default)]
    original_paths: HashMap<String, PathBuf>,
    /// What was written of a file in its *Get Info* window.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    comments: HashMap<String, String>,
    /// The program that opens a file from Mako, where it is not the one all of its kind open with.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    programs: HashMap<String, String>,
}

const fn default_tags_version() -> u32 {
    1
}

fn normalize_path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

impl TagStore {
    pub fn new() -> Self {
        Self {
            version: default_tags_version(),
            entries: HashMap::new(),
            original_paths: HashMap::new(),
            comments: HashMap::new(),
            programs: HashMap::new(),
        }
    }

    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_default()
    }

    /// Like `load_or_default`, and says when a file that is there could not be read, so that
    /// nobody saves an empty one over it.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(Self::new()),
            Err(why) => Err(why),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| CoreError::ConfigIo {
                path: parent.display().to_string(),
                source,
            })?;
        }
        let json = serde_json::to_string_pretty(self)?;
        // Written beside and then put in place: Finder and the desktop both read it, and must
        // never find half of it.
        let beside = path.with_extension(format!("json.{}", std::process::id()));
        std::fs::write(&beside, json)
            .and_then(|()| std::fs::rename(&beside, path))
            .map_err(|source| CoreError::ConfigIo {
                path: path.display().to_string(),
                source,
            })
    }

    pub fn tags_for(&self, path: &Path) -> Vec<TagColor> {
        if self.entries.is_empty() {
            return Vec::new();
        }
        let key = normalize_path_key(path);
        self.entries.get(&key).cloned().unwrap_or_default()
    }

    /// Whether anything is kept for `path`.
    pub fn knows(&self, path: &Path) -> bool {
        let key = normalize_path_key(path);
        self.entries.contains_key(&key) || self.comments.contains_key(&key) || self.programs.contains_key(&key)
    }

    pub fn comment_for(&self, path: &Path) -> &str {
        self.comments.get(&normalize_path_key(path)).map_or("", String::as_str)
    }

    /// Nothing is kept of a comment with nothing in it.
    pub fn set_comment(&mut self, path: &Path, comment: &str) {
        put(&mut self.comments, path, (!comment.trim().is_empty()).then_some(comment));
    }

    /// The program chosen for `path` alone.
    pub fn program_for(&self, path: &Path) -> Option<&str> {
        self.programs.get(&normalize_path_key(path)).map(String::as_str)
    }

    /// `None` has it open again with what opens all of its kind.
    pub fn set_program(&mut self, path: &Path, program: Option<&str>) {
        put(&mut self.programs, path, program);
    }

    /// Toggles `color` on `path`. Returns `true` if the tag is now present.
    pub fn toggle_tag(&mut self, path: &Path, color: TagColor) -> bool {
        let key = normalize_path_key(path);
        let list = self.entries.entry(key.clone()).or_default();
        if let Some(pos) = list.iter().position(|&c| c == color) {
            list.remove(pos);
            if list.is_empty() {
                self.entries.remove(&key);
                self.original_paths.remove(&key);
            }
            false
        } else {
            list.push(color);
            list.sort();
            self.original_paths.insert(key, path.to_path_buf());
            true
        }
    }

    /// Returns all known paths assigned to `color`.
    pub fn paths_with_tag(&self, color: TagColor) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for (key, tags) in &self.entries {
            if tags.contains(&color) {
                let p = self
                    .original_paths
                    .get(key)
                    .cloned()
                    .unwrap_or_else(|| PathBuf::from(key));
                out.push(p);
            }
        }
        out.sort();
        out
    }

    /// Keeps what is known of a file or folder when it is renamed or moved.
    pub fn update_path(&mut self, from: &Path, to: &Path) {
        let old_key = normalize_path_key(from);
        for map in [&mut self.comments, &mut self.programs] {
            if let Some(kept) = map.remove(&old_key) {
                map.insert(normalize_path_key(to), kept);
            }
        }
        if let Some(tags) = self.entries.remove(&old_key) {
            self.original_paths.remove(&old_key);
            let new_key = normalize_path_key(to);
            self.entries.insert(new_key.clone(), tags);
            self.original_paths.insert(new_key, to.to_path_buf());
        }
    }

    /// Forgets an entry that was deleted.
    pub fn remove_path(&mut self, path: &Path) {
        let key = normalize_path_key(path);
        self.entries.remove(&key);
        self.original_paths.remove(&key);
        self.comments.remove(&key);
        self.programs.remove(&key);
    }
}

fn put(map: &mut HashMap<String, String>, path: &Path, value: Option<&str>) {
    let key = normalize_path_key(path);
    match value {
        Some(value) => map.insert(key, value.to_owned()),
        None => map.remove(&key),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_query_and_rename_preserve_tags() {
        let mut store = TagStore::new();
        let p = PathBuf::from(r"C:\Users\Deon\Notes.txt");
        assert!(store.toggle_tag(&p, TagColor::Blue));
        assert!(store.toggle_tag(&p, TagColor::Red));
        assert_eq!(store.tags_for(&p), vec![TagColor::Red, TagColor::Blue]);
        assert_eq!(store.paths_with_tag(TagColor::Blue), vec![p.clone()]);

        let p2 = PathBuf::from(r"C:\Users\Deon\Archive\Notes.txt");
        store.update_path(&p, &p2);
        assert!(store.tags_for(&p).is_empty());
        assert_eq!(store.tags_for(&p2), vec![TagColor::Red, TagColor::Blue]);

        assert!(!store.toggle_tag(&p2, TagColor::Red));
        assert_eq!(store.tags_for(&p2), vec![TagColor::Blue]);
    }

    #[test]
    fn comments_and_a_program_go_along_with_the_file() {
        let (here, there) = (Path::new(r"C:\a\Notes.txt"), Path::new(r"C:\b\Notes.txt"));
        let mut store = TagStore::new();
        assert!(!store.knows(here));
        store.set_comment(here, "first\nsecond");
        store.set_program(here, Some("Paint"));
        let kept = serde_json::to_string(&store).unwrap();
        let mut store: TagStore = serde_json::from_str(&kept).unwrap();
        store.update_path(here, there);
        assert!(!store.knows(here));
        assert_eq!((store.comment_for(there), store.program_for(there)), ("first\nsecond", Some("Paint")));
        store.set_comment(there, "  ");
        store.set_program(there, None);
        assert!(!store.knows(there));
        store.set_comment(there, "x");
        store.remove_path(there);
        assert_eq!(store, TagStore::new());
    }
}
