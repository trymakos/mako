//! The page of one saved password: its site, its user name and the password, hidden until asked
//! for. What Windows is asked about, and what is done with its word, is in `password_work.rs`.

use shell_core::i18n::fill;
use shell_core::sonari::autofill::{Login, site_of};
use shell_core::sonari::settings::site_key;

use super::password_work::Said;
use super::prefs::{Key, button, group, info};
use super::prefs_list::Mark;
use super::prefs_lists::{Facts, Page};

/// As many dots for any password: its length is not told either.
const HIDDEN: &str = "••••••••••";
/// The most letters of a shown password that go on its row's line; a longer one goes under it.
const ON_THE_LINE: usize = 40;

/// What the page knows of the window's word about passwords.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Seen<'a> {
    /// The password shown, by its key.
    pub shown: Option<&'a str>,
    pub said: Option<Said>,
}

/// The site as said on the page: one without a certificate keeps the `http://` that says so.
fn site_words(login: &Login) -> String {
    if login.origin.starts_with("http://") { login.origin.clone() } else { site_of(&login.origin).to_string() }
}

pub(super) fn page(key: &str, facts: &Facts<'_>) -> Page {
    let t = facts.t;
    let Some(login) = facts.kept.login(key) else {
        return Page { title: t.pane_passwords.to_string(), groups: vec![group("", vec![info(t.passwords_none, "")])], ..Page::default() };
    };
    let pair = |name: &str, value: &str| fill(t.list_pair, &[&name, &value]);
    let shown = facts.login.shown == Some(key);
    let user = match login.username.is_empty() {
        true => info(t.ask_user, t.password_no_user),
        false => button(Key::LoginUser, &pair(t.ask_user, &login.username), t.ctx_copy),
    };
    let toggle = if shown { t.password_hide } else { t.password_show };
    let password = match shown {
        true if login.password.chars().count() > ON_THE_LINE => button(Key::LoginShow, t.ask_password, toggle).noted(&login.password),
        true => button(Key::LoginShow, &pair(t.ask_password, &login.password), toggle),
        false => button(Key::LoginShow, &pair(t.ask_password, HIDDEN), toggle),
    };
    let mut first = group(
        "",
        vec![
            button(Key::LoginOpen, &pair(t.password_site, &site_words(login)), t.open_button_now),
            user,
            password,
            button(Key::LoginCopy, t.password_copy, t.ctx_copy).noted(t.password_copy_note),
        ],
    );
    first.note = match facts.login.said {
        Some(Said::Copied) => t.password_copied,
        Some(Said::Refused) => t.password_not_confirmed,
        None => t.password_note,
    }
    .to_string();
    let last = group("", vec![button(Key::LoginEdit, t.password_edit_title, t.password_edit), button(Key::LoginRemove, t.password_remove_row, t.menu_remove)]);
    Page {
        title: site_of(&login.origin).to_string(),
        mark: Some(Mark::Site(site_key(&login.origin).unwrap_or_default())),
        groups: vec![first, last],
        ..Page::default()
    }
}

#[cfg(test)]
mod tests {
    use shell_core::Language;
    use shell_core::i18n::sonari_strings_in;
    use shell_core::sonari::autofill::login_key;

    use super::super::prefs_lists::tests::Sample;
    use super::*;
    use crate::sonari::prefs::Control;

    fn labels(page: &Page) -> Vec<String> {
        page.groups.iter().flat_map(|g| &g.rows).map(|row| format!("{} {}", row.label, row.note)).collect()
    }

    #[test]
    fn a_password_is_on_its_page_only_once_shown() {
        let t = sonari_strings_in(Language::EnUs);
        let mut sample = Sample::with_sites(0);
        sample.kept.save_login("https://www.site.example", "ana@site.example", "Hunter-2", 1);
        sample.kept.save_login("http://localhost:8602", "", &"x".repeat(60), 1);
        let key = login_key("https://www.site.example", "ana@site.example");
        let mut facts = sample.facts(t);
        let hidden = page(&key, &facts);
        assert_eq!(hidden.title, "site.example");
        assert!(labels(&hidden).iter().all(|words| !words.contains("Hunter-2")), "{:?}", labels(&hidden));
        assert!(labels(&hidden).iter().any(|words| words.contains("ana@site.example")));
        facts.login.shown = Some(&key);
        assert!(labels(&page(&key, &facts)).iter().any(|words| words.contains("Hunter-2")));

        // A long one goes under its row, and what has no user name or certificate says so.
        let long = login_key("http://localhost:8602", "");
        facts.login.shown = Some(&long);
        let shown = page(&long, &facts);
        let rows: Vec<_> = shown.groups.iter().flat_map(|g| &g.rows).collect();
        assert!(rows.iter().any(|row| row.note.len() == 60 && row.key == Key::LoginShow));
        assert!(rows.iter().any(|row| row.label.contains("http://localhost:8602")));
        assert!(rows.iter().any(|row| row.control == Control::Info(t.password_no_user.to_string())));
        assert!(!rows.iter().any(|row| row.key == Key::LoginUser), "nothing to copy");
    }

    #[test]
    fn one_that_is_gone_has_nothing_to_show() {
        let sample = Sample::with_sites(0);
        let gone = page("0123456789abcdef", &sample.facts(sonari_strings_in(Language::EnUs)));
        assert!(gone.groups.iter().flat_map(|g| &g.rows).all(|row| row.key == Key::Info));
    }
}
