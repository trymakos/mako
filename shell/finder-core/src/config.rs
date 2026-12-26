//! Persistent Finder preferences stored in `%APPDATA%\MakoShell\finder.json`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use shell_core::{CoreError, ScreenRect};

use crate::group::GroupBy;
use crate::model::{FinderLocation, SortColumn, SortOrder, ViewMode};
use crate::search::SearchFilter;
use crate::theme::FinderThemeMode;

/// Per-folder sort preference persisted inside `FinderConfig::folder_sorts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSortPref {
    pub column: SortColumn,
    pub order: SortOrder,
}

/// How a folder alone is shown. What was never changed in it goes as everywhere.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FolderView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ViewMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f32>,
    /// The columns of the list after the name, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<SortColumn>>,
}

/// Persistent user configuration for Mako Finder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinderConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub theme: FinderThemeMode,
    /// How a folder is shown when nothing else was chosen for it, as are the order, the size and
    /// the columns below.
    #[serde(default)]
    pub view_mode: ViewMode,
    #[serde(default)]
    pub sort_column: SortColumn,
    #[serde(default)]
    pub sort_order: SortOrder,
    #[serde(default = "default_folders_first")]
    pub folders_first: bool,
    #[serde(default)]
    pub show_hidden: bool,
    #[serde(default = "default_show_path_bar")]
    pub show_path_bar: bool,
    #[serde(default)]
    pub show_preview_pane: bool,
    #[serde(default)]
    pub pinned_favorites: Vec<PathBuf>,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    #[serde(default = "default_column_widths")]
    pub list_column_widths: [f32; 4],
    #[serde(default = "default_miller_width")]
    pub miller_column_width: f32,
    #[serde(default = "default_user_zoom_scale")]
    pub user_zoom_scale: f32,
    #[serde(default)]
    pub window_rect: Option<ScreenRect>,
    /// Per-folder sort overrides keyed by normalized location (e.g. Downloads sorted by newest).
    #[serde(default)]
    pub folder_sorts: HashMap<String, FolderSortPref>,
    /// What a folder is grouped by when nothing else was chosen for it.
    #[serde(default)]
    pub group_by: GroupBy,
    /// What *Use Groups* goes back to.
    #[serde(default = "default_last_group_by")]
    pub last_group_by: GroupBy,
    /// What each folder is grouped by, by the key of `folder_sorts`.
    #[serde(default)]
    pub folder_groups: HashMap<String, GroupBy>,
    /// How each folder is shown, by the key of `folder_sorts`.
    #[serde(default)]
    pub folder_views: HashMap<String, FolderView>,
    /// The columns of the list after the name, in order.
    #[serde(default = "default_list_columns")]
    pub list_columns: Vec<SortColumn>,
    #[serde(default = "default_tags_column_width")]
    pub tags_column_width: f32,
    #[serde(default = "default_true")]
    pub show_status_bar: bool,
    #[serde(default = "default_true")]
    pub show_sidebar: bool,
    /// The tab bar with a single tab too.
    #[serde(default)]
    pub show_tab_bar: bool,
    /// The size of the files' names, in points.
    #[serde(default = "default_text_size")]
    pub text_size: u8,
    /// Between the icons, 1 as they come.
    #[serde(default = "default_grid_spacing")]
    pub grid_spacing: f32,
    /// The name at the right of the icon, not below it.
    #[serde(default)]
    pub labels_on_the_right: bool,
    /// A line more under the name of an icon: how many items a folder has, how large a picture is.
    #[serde(default)]
    pub show_item_info: bool,
    /// The size of the folders too, in the list.
    #[serde(default)]
    pub calculate_all_sizes: bool,
    /// The last folders visited, the latest first.
    #[serde(default)]
    pub recent_folders: Vec<PathBuf>,
    /// The searches kept in the sidebar, macOS' smart folders.
    #[serde(default)]
    pub saved_searches: Vec<SavedSearch>,
    /// The sections of the sidebar that show only their title.
    #[serde(default)]
    pub folded_sections: Vec<String>,
}

/// A search that is made again each time it is opened.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SavedSearch {
    pub root: PathBuf,
    pub query: String,
    #[serde(default, skip_serializing_if = "SearchFilter::is_none")]
    pub filter: SearchFilter,
}

/// The most folders *Recent Folders* remembers, as on the Mac.
const RECENT_FOLDERS: usize = 10;
/// How many folders each list of what was chosen for one alone has at most.
const FOLDERS_KEPT: usize = 4096;

pub const TEXT_SIZES: [u8; 7] = [10, 11, 12, 13, 14, 15, 16];

const fn default_true() -> bool {
    true
}

const fn default_last_group_by() -> GroupBy {
    GroupBy::Kind
}

fn default_list_columns() -> Vec<SortColumn> {
    vec![SortColumn::Size, SortColumn::Kind, SortColumn::Modified]
}

const fn default_tags_column_width() -> f32 {
    120.0
}

const fn default_text_size() -> u8 {
    12
}

const fn default_grid_spacing() -> f32 {
    1.0
}

const fn default_version() -> u32 {
    1
}

const fn default_folders_first() -> bool {
    true
}

const fn default_show_path_bar() -> bool {
    true
}

const fn default_sidebar_width() -> f32 {
    214.0
}

const fn default_column_widths() -> [f32; 4] {
    // [Name_weight_or_min, Size, Kind, Date Modified]
    [420.0, 96.0, 148.0, 210.0]
}

const fn default_miller_width() -> f32 {
    244.0
}

const fn default_user_zoom_scale() -> f32 {
    1.0
}

impl Default for FinderConfig {
    fn default() -> Self {
        Self {
            version: default_version(),
            theme: FinderThemeMode::Dark,
            view_mode: ViewMode::List,
            sort_column: SortColumn::Name,
            sort_order: SortOrder::Asc,
            folders_first: default_folders_first(),
            show_hidden: false,
            show_path_bar: default_show_path_bar(),
            show_preview_pane: false,
            pinned_favorites: Vec::new(),
            sidebar_width: default_sidebar_width(),
            list_column_widths: default_column_widths(),
            miller_column_width: default_miller_width(),
            user_zoom_scale: default_user_zoom_scale(),
            window_rect: None,
            folder_sorts: HashMap::new(),
            group_by: GroupBy::None,
            last_group_by: default_last_group_by(),
            folder_groups: HashMap::new(),
            folder_views: HashMap::new(),
            list_columns: default_list_columns(),
            tags_column_width: default_tags_column_width(),
            show_status_bar: true,
            show_sidebar: true,
            show_tab_bar: false,
            text_size: default_text_size(),
            grid_spacing: default_grid_spacing(),
            labels_on_the_right: false,
            show_item_info: false,
            calculate_all_sizes: false,
            recent_folders: Vec::new(),
            saved_searches: Vec::new(),
            folded_sections: Vec::new(),
        }
    }
}

impl FinderConfig {
    pub fn load_or_create(path: &Path) -> Self {
        if path.exists()
            && let Ok(raw) = std::fs::read_to_string(path)
            && let Ok(mut cfg) = serde_json::from_str::<Self>(&raw)
        {
            cfg.clamp_geometry();
            return cfg;
        }
        let cfg = Self::default();
        let _ = cfg.save(path);
        cfg
    }

    pub fn save(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| CoreError::ConfigIo {
                path: parent.display().to_string(),
                source,
            })?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json).map_err(|source| CoreError::ConfigIo {
            path: path.display().to_string(),
            source,
        })
    }

    pub fn clamp_geometry(&mut self) {
        self.sidebar_width = self.sidebar_width.clamp(168.0, 340.0);
        self.miller_column_width = self.miller_column_width.clamp(180.0, 420.0);
        self.list_column_widths[0] = self.list_column_widths[0].clamp(160.0, 1200.0);
        self.list_column_widths[1] = self.list_column_widths[1].clamp(64.0, 240.0);
        self.list_column_widths[2] = self.list_column_widths[2].clamp(84.0, 320.0);
        self.list_column_widths[3] = self.list_column_widths[3].clamp(130.0, 360.0);
        self.user_zoom_scale = self.user_zoom_scale.clamp(0.75, 2.0);
        self.tags_column_width = self.tags_column_width.clamp(64.0, 360.0);
        self.text_size = self.text_size.clamp(TEXT_SIZES[0], TEXT_SIZES[TEXT_SIZES.len() - 1]);
        self.grid_spacing = self.grid_spacing.clamp(0.5, 2.0);
        each_column_once(&mut self.list_columns);
        for view in self.folder_views.values_mut() {
            view.zoom = view.zoom.map(|zoom| zoom.clamp(0.75, 2.0));
            view.columns.iter_mut().for_each(each_column_once);
        }
        self.recent_folders.truncate(RECENT_FOLDERS);
    }

    /// How much larger than as they come the names of the files are.
    pub fn text_scale(&self) -> f32 {
        f32::from(self.text_size) / f32::from(default_text_size())
    }

    /// How wide a column of the list after the name is. The dates share theirs.
    pub fn list_column_width(&self, column: SortColumn) -> f32 {
        match column {
            SortColumn::Name => self.list_column_widths[0],
            SortColumn::Size => self.list_column_widths[1],
            SortColumn::Kind => self.list_column_widths[2],
            SortColumn::Modified | SortColumn::DateAdded | SortColumn::LastOpened => self.list_column_widths[3],
            SortColumn::Tags => self.tags_column_width,
        }
    }

    pub fn set_list_column_width(&mut self, column: SortColumn, width: f32) {
        match column {
            SortColumn::Name => self.list_column_widths[0] = width,
            SortColumn::Size => self.list_column_widths[1] = width,
            SortColumn::Kind => self.list_column_widths[2] = width,
            SortColumn::Modified | SortColumn::DateAdded | SortColumn::LastOpened => {
                self.list_column_widths[3] = width;
            }
            SortColumn::Tags => self.tags_column_width = width,
        }
    }

    /// What was chosen for `location` alone. A search looks as the folder it is made in until it
    /// is changed itself.
    fn folder_view(&self, location: &FinderLocation) -> Option<&FolderView> {
        if self.folder_views.is_empty() {
            return None;
        }
        self.folder_views.get(&Self::location_sort_key(location)).or_else(|| match location {
            FinderLocation::Search { root, .. } => self.folder_views.get(&folder_key(root)),
            _ => None,
        })
    }

    fn change_folder_view(&mut self, location: &FinderLocation, change: impl FnOnce(&mut FolderView)) {
        let mut view = self.folder_view(location).cloned().unwrap_or_default();
        change(&mut view);
        remember(&mut self.folder_views, Self::location_sort_key(location), view);
    }

    /// The view `location` is shown in.
    pub fn view_for_location(&self, location: &FinderLocation) -> ViewMode {
        self.folder_view(location).and_then(|view| view.mode).unwrap_or(self.view_mode)
    }

    /// Shows `location`, and no other folder, in `mode` from now on.
    pub fn set_view_for_location(&mut self, location: &FinderLocation, mode: ViewMode) {
        self.change_folder_view(location, |view| view.mode = Some(mode));
    }

    /// How large the files of `location` are, 1 as they come.
    pub fn zoom_for_location(&self, location: &FinderLocation) -> f32 {
        self.folder_view(location).and_then(|view| view.zoom).unwrap_or(self.user_zoom_scale)
    }

    pub fn set_zoom_for_location(&mut self, location: &FinderLocation, zoom: f32) {
        self.change_folder_view(location, |view| view.zoom = Some(zoom));
    }

    /// The columns after the name `location` has. One with a date gives way to the date the files
    /// are sorted by, when that has no column.
    pub fn columns_for_location(&self, location: &FinderLocation) -> Vec<SortColumn> {
        let own = self.folder_view(location).and_then(|view| view.columns.as_ref());
        let mut shown = own.unwrap_or(&self.list_columns).clone();
        show_the_date(&mut shown, self.sort_for_location(location).0);
        shown
    }

    /// Shows the column in `location`, or takes it out. The name stays.
    pub fn toggle_column_for_location(&mut self, location: &FinderLocation, column: SortColumn) {
        if column == SortColumn::Name {
            return;
        }
        let mut shown = self.columns_for_location(location);
        if let Some(at) = shown.iter().position(|&known| known == column) {
            shown.remove(at);
        } else {
            shown.push(column);
        }
        self.change_folder_view(location, |view| view.columns = Some(shown));
    }

    /// Shows as `location` every folder that nothing was chosen for.
    pub fn use_as_defaults(&mut self, location: &FinderLocation) {
        let columns = self.columns_for_location(location);
        self.view_mode = self.view_for_location(location);
        self.user_zoom_scale = self.zoom_for_location(location);
        self.group_by = self.group_for_location(location);
        (self.sort_column, self.sort_order) = self.sort_for_location(location);
        self.list_columns = columns;
    }

    /// Whether `location` is shown as a folder that nothing was chosen for.
    pub fn is_as_the_defaults(&self, location: &FinderLocation) -> bool {
        self.view_for_location(location) == self.view_mode
            && (self.zoom_for_location(location) - self.user_zoom_scale).abs() < 1e-4
            && self.group_for_location(location) == self.group_by
            && self.sort_for_location(location) == (self.sort_column, self.sort_order)
            && self.columns_for_location(location) == self.list_columns
    }

    /// What was chosen for a folder, and for those in it, goes with it to its new name. Whether
    /// anything had been.
    pub fn folders_renamed(&mut self, renamed: &[(PathBuf, PathBuf)]) -> bool {
        let mut any = false;
        for (from, to) in renamed {
            let (from, to) = (folder_key(from), folder_key(to));
            any |= rename_folder(&mut self.folder_sorts, &from, &to);
            any |= rename_folder(&mut self.folder_groups, &from, &to);
            any |= rename_folder(&mut self.folder_views, &from, &to);
        }
        any
    }

    /// What `location` is grouped by.
    pub fn group_for_location(&self, location: &FinderLocation) -> GroupBy {
        self.folder_groups.get(&Self::location_sort_key(location)).copied().unwrap_or(self.group_by)
    }

    pub fn set_group_for_location(&mut self, location: &FinderLocation, by: GroupBy) {
        if by != GroupBy::None {
            self.last_group_by = by;
        }
        remember(&mut self.folder_groups, Self::location_sort_key(location), by);
    }

    /// Keeps a search in the sidebar.
    pub fn save_search(&mut self, search: SavedSearch) {
        if !self.saved_searches.contains(&search) {
            self.saved_searches.push(search);
        }
    }

    /// Says that `folder` was visited. Whether the list changed.
    pub fn note_recent_folder(&mut self, folder: &Path) -> bool {
        if self.recent_folders.first().is_some_and(|last| last == folder) {
            return false;
        }
        self.recent_folders.retain(|known| known != folder);
        self.recent_folders.insert(0, folder.to_path_buf());
        self.recent_folders.truncate(RECENT_FOLDERS);
        true
    }

    /// Canonical key used to remember per-folder sort order in `folder_sorts`.
    pub fn location_sort_key(location: &FinderLocation) -> String {
        match location {
            FinderLocation::Directory(p) => folder_key(p),
            FinderLocation::Recents => "virtual:recents".to_string(),
            FinderLocation::Applications => "virtual:applications".to_string(),
            FinderLocation::ThisPc => "virtual:this_pc".to_string(),
            FinderLocation::Trash => "virtual:trash".to_string(),
            FinderLocation::Nowhere => "virtual:nowhere".to_string(),
            FinderLocation::Tag(color) => format!("virtual:tag:{color:?}").to_ascii_lowercase(),
            FinderLocation::Search { root, .. } => format!("virtual:search:{}", folder_key(root)),
        }
    }

    /// Returns whether `location` is a "most-recent-first" special folder by default (Downloads / Recents).
    pub fn is_recent_first_location(location: &FinderLocation) -> bool {
        match location {
            FinderLocation::Recents => true,
            FinderLocation::Directory(p) => p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("downloads")),
            _ => false,
        }
    }

    /// Effective `(SortColumn, SortOrder)` for `location`: per-folder override first, then
    /// macOS smart defaults (`Downloads` -> Date Added newest first, `Recents` -> Modified newest first),
    /// falling back to the global `(sort_column, sort_order)`.
    pub fn sort_for_location(&self, location: &FinderLocation) -> (SortColumn, SortOrder) {
        let key = Self::location_sort_key(location);
        if let Some(pref) = self.folder_sorts.get(&key) {
            return (pref.column, pref.order);
        }
        match location {
            FinderLocation::Directory(p)
                if p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("downloads")) =>
            {
                (SortColumn::DateAdded, SortOrder::Desc)
            }
            FinderLocation::Recents => (SortColumn::Modified, SortOrder::Desc),
            FinderLocation::Search { root, .. } => {
                self.sort_for_location(&FinderLocation::Directory(root.clone()))
            }
            _ => (self.sort_column, self.sort_order),
        }
    }

    /// Sorts `location`, and no other folder, by `column` from now on. The date it was sorted by
    /// keeps its column.
    pub fn set_sort_for_location(
        &mut self,
        location: &FinderLocation,
        column: SortColumn,
        order: SortOrder,
    ) {
        let shown = self.columns_for_location(location);
        remember(
            &mut self.folder_sorts,
            Self::location_sort_key(location),
            FolderSortPref { column, order },
        );
        if self.columns_for_location(location) != shown {
            self.change_folder_view(location, |view| {
                let mut shown = shown;
                show_the_date(&mut shown, column);
                view.columns = Some(shown);
            });
        }
    }
}

/// What a folder goes by in the settings.
fn folder_key(folder: &Path) -> String {
    folder.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase()
}

/// Keeps `what` for `folder`. When there is no room, one of the others is forgotten.
fn remember<T>(kept: &mut HashMap<String, T>, folder: String, what: T) {
    if kept.len() >= FOLDERS_KEPT
        && !kept.contains_key(&folder)
        && let Some(other) = kept.keys().next().cloned()
    {
        kept.remove(&other);
    }
    kept.insert(folder, what);
}

fn rename_folder<T>(kept: &mut HashMap<String, T>, from: &str, to: &str) -> bool {
    let is_in_it = |key: &str| {
        key.strip_prefix(from).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
    };
    let known: Vec<String> = kept.keys().filter(|key| is_in_it(key)).cloned().collect();
    for key in &known {
        if let Some(what) = kept.remove(key) {
            kept.insert(format!("{to}{}", &key[from.len()..]), what);
        }
    }
    !known.is_empty()
}

/// Each column once, without the name, which is always there.
fn each_column_once(columns: &mut Vec<SortColumn>) {
    let mut seen = vec![SortColumn::Name];
    columns.retain(|column| {
        let is_new = !seen.contains(column);
        seen.push(*column);
        is_new
    });
}

/// Puts the date the files are sorted by where another is, their own first, when it has no column.
fn show_the_date(columns: &mut [SortColumn], sorted: SortColumn) {
    if !sorted.is_date() || columns.contains(&sorted) {
        return;
    }
    let own = columns.iter().position(|&column| column == SortColumn::Modified);
    if let Some(at) = own.or_else(|| columns.iter().rposition(|column| column.is_date())) {
        columns[at] = sorted;
    }
}

// Windows alone: only there are folders between the `\` of a path.
#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips_and_clamps() {
        let mut cfg = FinderConfig {
            sidebar_width: 999.0,
            ..FinderConfig::default()
        };
        cfg.clamp_geometry();
        assert_eq!(cfg.sidebar_width, 340.0);

        let json = serde_json::to_string(&cfg).expect("serialize");
        let parsed: FinderConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, cfg);

        // Legacy finder.json without new Pro fields loads cleanly with defaults.
        let legacy: FinderConfig = serde_json::from_str(r#"{"version":1}"#).expect("legacy json");
        assert!(legacy.show_path_bar);
        assert!(!legacy.show_preview_pane);
        assert!(legacy.pinned_favorites.is_empty());
        assert!(legacy.folder_sorts.is_empty());

        // Downloads defaults to DateAdded Desc (most recently downloaded first) while Documents stays Name Asc.
        let dl = FinderLocation::Directory(PathBuf::from(r"C:\Users\Someone\Downloads"));
        let docs = FinderLocation::Directory(PathBuf::from(r"C:\Users\Someone\Documents"));
        assert_eq!(legacy.sort_for_location(&dl), (SortColumn::DateAdded, SortOrder::Desc));
        assert_eq!(legacy.sort_for_location(&docs), (SortColumn::Name, SortOrder::Asc));

        let mut per_dir = legacy;
        per_dir.set_sort_for_location(&dl, SortColumn::Name, SortOrder::Asc);
        assert_eq!(per_dir.sort_for_location(&dl), (SortColumn::Name, SortOrder::Asc));
        assert_eq!(per_dir.sort_column, SortColumn::Name);
    }

    fn folder(path: &str) -> FinderLocation {
        FinderLocation::Directory(PathBuf::from(path))
    }

    #[test]
    fn what_is_chosen_for_a_folder_is_for_it_alone() {
        let (docs, inside, other) = (folder(r"C:\Docs"), folder(r"C:\Docs\Old"), folder(r"C:\Music"));
        let mut cfg = FinderConfig { view_mode: ViewMode::Columns, ..FinderConfig::default() };
        let plain = cfg.clone();
        for mode in ViewMode::ALL {
            cfg.set_view_for_location(&docs, mode);
        }
        cfg.set_view_for_location(&docs, ViewMode::Icons);
        cfg.set_zoom_for_location(&docs, 1.5);
        cfg.set_sort_for_location(&docs, SortColumn::Size, SortOrder::Desc);
        cfg.toggle_column_for_location(&docs, SortColumn::Tags);
        let kept: FinderConfig = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(kept, cfg);
        assert_eq!(kept.view_for_location(&folder(r"c:/docs/")), ViewMode::Icons);
        assert!((kept.zoom_for_location(&docs) - 1.5).abs() < 1e-4);
        assert!(kept.columns_for_location(&docs).contains(&SortColumn::Tags));
        for place in [&inside, &other, &FinderLocation::ThisPc] {
            assert!(kept.is_as_the_defaults(place), "{place:?}");
            assert_eq!(kept.view_for_location(place), ViewMode::Columns);
            assert_eq!(kept.sort_for_location(place), plain.sort_for_location(place));
            assert_eq!(kept.columns_for_location(place), plain.columns_for_location(place));
        }

        // The others go as it when they are told to, but for one that has its own.
        cfg.set_view_for_location(&other, ViewMode::Gallery);
        assert!(!cfg.is_as_the_defaults(&docs));
        cfg.use_as_defaults(&docs);
        assert!(cfg.is_as_the_defaults(&docs) && cfg.is_as_the_defaults(&inside));
        assert_eq!(cfg.view_for_location(&other), ViewMode::Gallery);
    }

    #[test]
    fn the_date_a_folder_was_sorted_by_keeps_its_column() {
        use SortColumn::{DateAdded, LastOpened, Modified, Name};
        let (downloads, docs) = (folder(r"C:\Users\Someone\Downloads"), folder(r"C:\Docs"));
        let mut cfg = FinderConfig::default();
        let dates = |cfg: &FinderConfig, place: &FinderLocation| {
            let mut shown = cfg.columns_for_location(place);
            shown.retain(|column| column.is_date());
            shown
        };
        assert_eq!(dates(&cfg, &downloads), [DateAdded]);
        cfg.set_sort_for_location(&downloads, Name, SortOrder::Asc);
        assert_eq!(dates(&cfg, &downloads), [DateAdded]);

        for (by, shown) in [(DateAdded, DateAdded), (Name, DateAdded), (LastOpened, LastOpened), (Modified, Modified)] {
            cfg.set_sort_for_location(&docs, by, SortOrder::Asc);
            assert_eq!(dates(&cfg, &docs), [shown], "{by:?}");
        }
        // Two dates chosen by hand both stay.
        cfg.toggle_column_for_location(&docs, DateAdded);
        cfg.set_sort_for_location(&docs, DateAdded, SortOrder::Desc);
        cfg.set_sort_for_location(&docs, Name, SortOrder::Asc);
        assert_eq!(dates(&cfg, &docs), [Modified, DateAdded]);
    }

    #[test]
    fn a_folder_takes_what_was_chosen_for_it_to_its_new_name() {
        let mut cfg = FinderConfig::default();
        for place in [r"C:\Docs", r"C:\Docs\Old", r"C:\Docs2"] {
            cfg.set_view_for_location(&folder(place), ViewMode::Gallery);
            cfg.set_sort_for_location(&folder(place), SortColumn::Kind, SortOrder::Desc);
        }
        assert!(cfg.folders_renamed(&[(PathBuf::from(r"C:\Docs"), PathBuf::from(r"C:\Papers"))]));
        for place in [r"C:\Papers", r"C:\Papers\Old", r"C:\Docs2"] {
            assert_eq!(cfg.view_for_location(&folder(place)), ViewMode::Gallery, "{place}");
            assert_eq!(cfg.sort_for_location(&folder(place)).0, SortColumn::Kind, "{place}");
        }
        assert!(cfg.is_as_the_defaults(&folder(r"C:\Docs")));
        assert!(!cfg.folders_renamed(&[(PathBuf::from(r"C:\a.txt"), PathBuf::from(r"C:\b.txt"))]));
    }

    #[test]
    fn a_search_looks_as_the_folder_it_is_made_in() {
        let docs = folder(r"C:\Docs");
        let search = FinderLocation::Search {
            root: PathBuf::from(r"C:\Docs"),
            query: "plan".to_string(),
            filter: SearchFilter::default(),
        };
        let mut cfg = FinderConfig::default();
        cfg.set_view_for_location(&docs, ViewMode::Icons);
        cfg.set_sort_for_location(&docs, SortColumn::Size, SortOrder::Desc);
        assert_eq!(cfg.view_for_location(&search), ViewMode::Icons);
        assert_eq!(cfg.sort_for_location(&search), (SortColumn::Size, SortOrder::Desc));
        cfg.set_view_for_location(&search, ViewMode::List);
        assert_eq!(cfg.view_for_location(&search), ViewMode::List);
        assert_eq!(cfg.view_for_location(&docs), ViewMode::Icons);
    }

    #[test]
    fn a_full_list_of_folders_loses_one_and_not_all() {
        let mut cfg = FinderConfig::default();
        for at in 0..=FOLDERS_KEPT {
            cfg.set_view_for_location(&folder(&format!(r"C:\{at}")), ViewMode::Icons);
        }
        assert_eq!(cfg.folder_views.len(), FOLDERS_KEPT);
        assert_eq!(cfg.view_for_location(&folder(&format!(r"C:\{FOLDERS_KEPT}"))), ViewMode::Icons);
    }
}
