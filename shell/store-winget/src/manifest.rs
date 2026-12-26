//! What an app's description at winget says of its installers.
//!
//! winget keeps each description it reads in the user's temporary folder. Which of the installers
//! it would take, winget itself says; the address of that one is only in there. It is a file of
//! winget's own: whatever does not look as expected here is left for winget to get by itself.

/// One of the files that put an app in a PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Installer {
    pub machine: String,
    pub kind: String,
    pub scope: String,
    pub locale: String,
    pub url: String,
    pub sum: String,
}

/// What is known of the installer that is wanted. What is empty is not known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub machine: String,
    /// Any of these.
    pub kinds: Vec<String>,
    pub scope: String,
    pub locale: String,
}

/// The kinds of installer that can take the place of what one of `kind` put here, as winget has it.
fn relatives(kind: &str) -> &'static [&'static str] {
    let sets: [&[&str]; 3] = [&["exe", "inno", "nullsoft", "burn"], &["msi", "wix"], &["msix", "msstore"]];
    sets.into_iter().find(|set| set.iter().any(|one| one.eq_ignore_ascii_case(kind))).unwrap_or_default()
}

/// The kinds that an app which `old` put here can be made newer with, when winget would take `new`
/// on a PC without it.
pub(crate) fn kinds_over(old: &str, new: &str) -> Vec<String> {
    let kin = relatives(old);
    let fits = kin.is_empty() || kin.iter().any(|one| one.eq_ignore_ascii_case(new));
    if fits { vec![new.to_string()] } else { kin.iter().map(|one| (*one).to_string()).collect() }
}

/// The value of a line's `key: value`, without its quotes.
fn value(text: &str) -> String {
    let text = text.trim();
    let bare = ['\'', '"'].iter().find_map(|&mark| text.strip_prefix(mark)?.strip_suffix(mark));
    bare.unwrap_or(text).to_string()
}

impl Installer {
    fn learn(&mut self, line: &str) {
        let Some((key, text)) = line.split_once(':') else { return };
        let place = match key {
            "Architecture" => &mut self.machine,
            "InstallerType" => &mut self.kind,
            "Scope" => &mut self.scope,
            "InstallerLocale" => &mut self.locale,
            "InstallerUrl" => &mut self.url,
            "InstallerSha256" => &mut self.sum,
            _ => return,
        };
        *place = value(text);
    }

    fn is(&self, wanted: &Wanted) -> bool {
        let same = |here: &str, there: &str| here.is_empty() || there.is_empty() || here.eq_ignore_ascii_case(there);
        same(&self.machine, &wanted.machine)
            && (wanted.kinds.is_empty() || wanted.kinds.iter().any(|kind| same(&self.kind, kind)))
            && same(&self.scope, &wanted.scope)
            && same(&self.locale, &wanted.locale)
    }

    /// Whether its address and its sum are what they should be.
    fn is_whole(&self) -> bool {
        let sum = self.sum.len() == 64 && self.sum.bytes().all(|byte| byte.is_ascii_hexdigit());
        sum && self.url.starts_with("https://") && self.url.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'\\')
    }
}

/// The installers in a description. What is said once for all of them is in each.
fn installers(text: &str) -> Vec<Installer> {
    let (mut all, mut shared) = (Vec::<Installer>::new(), Installer::default());
    let mut inside = false;
    for line in text.lines() {
        let deep = line.len() - line.trim_start().len();
        let words = line.trim_start();
        match (deep, words.strip_prefix("- ")) {
            (0, None) => {
                inside = words.trim_end() == "Installers:";
                shared.learn(words);
            }
            (0, Some(first)) if inside => {
                all.push(Installer::default());
                all.last_mut().expect("just put").learn(first);
            }
            // Deeper is something else's: an entry of Windows' list has a type of its own.
            (2, None) if inside => {
                if let Some(installer) = all.last_mut() {
                    installer.learn(words);
                }
            }
            _ => {}
        }
    }
    let or = |mine: &mut String, of_all: &String| {
        if mine.is_empty() {
            mine.clone_from(of_all);
        }
    };
    for one in &mut all {
        or(&mut one.kind, &shared.kind);
        or(&mut one.scope, &shared.scope);
        or(&mut one.locale, &shared.locale);
    }
    all
}

/// The installer that is wanted: its address and its sum. `None` if it could be more than one file.
pub(crate) fn the_one(text: &str, wanted: &Wanted) -> Option<(String, String)> {
    let fit: Vec<Installer> = installers(text).into_iter().filter(|one| one.is(wanted)).collect();
    let first = fit.first().filter(|one| one.is_whole())?;
    let alone = fit.iter().all(|one| one.sum.eq_ignore_ascii_case(&first.sum));
    alone.then(|| (first.url.clone(), first.sum.to_ascii_lowercase()))
}

/// Whether `name` is the same as the name of a folder.
pub(crate) fn is_plain(name: &str) -> bool {
    let fits = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '+');
    (1..=120).contains(&name.len()) && name.chars().all(fits) && !name.ends_with('.') && !name.contains("..")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMS: [&str; 3] = [
        "CE3267F5C4E7E42F847E00F4B20234DA6150647203033CDDE34A69593EFC3152",
        "8F6F564E628D35F20FDF0F38FA827F843C29B834C2E16F5E70091ACAC259DF95",
        "670E694A5C91633D28AB0DF689B4DBF92021183CFE82270AE552CB617A0A07ED",
    ];

    fn description() -> String {
        let [first, second, third] = SUMS;
        format!(
            "Author: Someone\n\
             InstallerType: nullsoft\n\
             Installers:\n\
             - Architecture: x64\n  ExpectedReturnCodes:\n  - InstallerReturnCode: 5\n    InstallerType: no\n\
             \x20 InstallerSha256: {first}\n  InstallerUrl: https://example.com/app-x64.exe\n  Scope: user\n\
             - Architecture: x64\n  InstallerSha256: {first}\n  InstallerUrl: 'https://example.com/app-x64.exe'\n  Scope: machine\n\
             - AppsAndFeaturesEntries:\n  - DisplayName: App\n  Architecture: x86\n  InstallerSha256: {second}\n\
             \x20 InstallerUrl: https://example.com/app-x86.exe\n\
             - Architecture: x64\n  InstallerSha256: {third}\n  InstallerType: portable\n\
             \x20 InstallerUrl: https://example.com/app.zip\n\
             License: MIT\n\
             Localization:\n- PackageLocale: fr-FR\n  InstallerUrl: https://example.com/other\n"
        )
    }

    fn wanted(machine: &str, kind: &str, scope: &str) -> Wanted {
        Wanted { machine: machine.into(), kinds: vec![kind.into()], scope: scope.into(), locale: String::new() }
    }

    fn address(wanted: Wanted) -> Option<String> {
        the_one(&description(), &wanted).map(|(url, _)| url)
    }

    #[test]
    fn the_installer_of_this_pc_is_found_in_the_description() {
        assert_eq!(installers(&description()).len(), 4);
        assert_eq!(address(wanted("X64", "Nullsoft", "User")).as_deref(), Some("https://example.com/app-x64.exe"));
        assert_eq!(address(wanted("x86", "", "")).as_deref(), Some("https://example.com/app-x86.exe"));
        assert_eq!(address(wanted("x64", "portable", "")).as_deref(), Some("https://example.com/app.zip"));
        let sum = the_one(&description(), &wanted("x64", "nullsoft", "machine")).map(|(_, sum)| sum);
        assert_eq!(sum, Some(SUMS[0].to_ascii_lowercase()));
    }

    #[test]
    fn what_could_be_two_files_is_left_to_winget() {
        assert_eq!(address(wanted("x64", "", "")), None);
        assert_eq!(address(wanted("arm64", "", "")), None);
        assert_eq!(the_one("nothing of the kind", &Wanted::default()), None);
    }

    #[test]
    fn what_is_here_is_made_newer_by_an_installer_of_its_own_kind() {
        assert_eq!(kinds_over("nullsoft", "msi"), ["exe", "inno", "nullsoft", "burn"]);
        assert_eq!(kinds_over("exe", "inno"), ["inno"]);
        assert_eq!(kinds_over("Msi", "wix"), ["wix"]);
        assert_eq!(kinds_over("", "msi"), ["msi"]);
        assert_eq!(kinds_over("portable", "zip"), ["zip"]);
        let over = |old: &str| Wanted { kinds: kinds_over(old, "portable"), ..wanted("x64", "", "user") };
        assert_eq!(address(over("exe")).as_deref(), Some("https://example.com/app-x64.exe"));
        assert_eq!(address(over("msi")), None, "there is none of its kind");
    }

    #[test]
    fn an_address_that_is_not_safe_or_has_no_sum_is_left_to_winget() {
        let with = |url: &str, sum: &str| {
            let text = format!("Installers:\n- Architecture: x64\n  InstallerSha256: {sum}\n  InstallerUrl: {url}\n");
            the_one(&text, &Wanted::default())
        };
        assert!(with("https://example.com/a.exe", SUMS[0]).is_some());
        assert_eq!(with("http://example.com/a.exe", SUMS[0]), None);
        assert_eq!(with("https://example.com/a.exe", "CE32"), None);
        assert_eq!(with("\"https://example.com/\\u0061.exe\"", SUMS[0]), None);
    }

    #[test]
    fn a_name_that_is_not_a_folders_is_left_to_winget() {
        assert!(is_plain("Notepad++.Notepad++") && is_plain("8.9.9.1"));
        for odd in ["", "a/b", r"a\b", "..", "a..b", "1.0 (beta)", "end.", "c:"] {
            assert!(!is_plain(odd), "{odd}");
        }
    }
}
