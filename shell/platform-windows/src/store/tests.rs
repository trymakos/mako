use std::time::Duration;

use store_core::{App, Details, Here, Local};

use super::held::Held;
use super::snapshots::store;
use super::*;
use crate::app_menus::testing;

fn id(name: &str) -> AppId {
    AppId { source: Source::Store, id: name.to_string() }
}

fn app(name: &str) -> App {
    App::named(id(name), name)
}

fn at(app: &StoreApp, spot: Spot) -> (f32, f32) {
    let frame = app.frame();
    let at = match spot {
        Spot::Tab(row) => frame.row(row),
        Spot::Mine => frame.mine(),
        Spot::Back => frame.back(),
        Spot::Piece(at) => frame.piece(&app.page.pieces[at], app.scroll, &app.place().shelves),
        spot => panic!("{spot:?} has no place here"),
    };
    (at.center_x(), at.center_y())
}

/// The first piece that does `act`.
fn piece(app: &StoreApp, act: &Act) -> Spot {
    Spot::Piece(app.page.pieces.iter().position(|piece| piece.act.as_ref() == Some(act)).expect("it is on the page"))
}

/// A store that found these apps for "word".
fn found(names: &[&str]) -> StoreApp {
    let mut store = store(1081, 663, 1.0, true, Language::EnUs);
    store.go(Route::Search("word".into()));
    let apps = names.iter().map(|name| app(name)).collect();
    store.learn(Told::Found { words: "word".into(), apps: Some(apps), last: true });
    store.rebuild();
    store
}

fn come_to_rest(store: &mut StoreApp) {
    let mut now = Instant::now();
    for _ in 0..400 {
        if !store.moves() {
            return;
        }
        now += Duration::from_millis(16);
        store.step(now);
    }
    panic!("it still moves after six seconds");
}

#[test]
fn every_page_is_laid_out_and_the_sidebar_opens_them() {
    let mut store = store(1081, 663, 1.0, true, Language::PtBr);
    for tab in (0..TABS).chain([MINE]) {
        let spot = if tab == MINE { Spot::Mine } else { Spot::Tab(tab) };
        let (x, y) = at(&store, spot);
        assert_eq!(store.hit(x, y), Some(spot));
        store.show_tab(tab);
        assert!(!store.page.pieces.is_empty(), "{tab}");
        assert!(!store.moves(), "a row of the sidebar changes the page at once");
    }
}

#[test]
fn an_app_opens_over_the_page_and_back_finds_it_as_it_was() {
    let names: Vec<String> = (0..60).map(|at| format!("app{at}")).collect();
    let mut store = found(&names.iter().map(String::as_str).collect::<Vec<_>>());
    store.drawn();
    store.scroll_by(300.0);
    come_to_rest(&mut store);
    let left = store.scroll;
    assert!(left > 200.0);
    store.go(Route::App(id("app30")));
    assert!(store.passing.is_some(), "it comes from the side");
    assert_eq!(store.scroll, 0.0);
    store.draw_passing();
    come_to_rest(&mut store);
    let (x, y) = at(&store, Spot::Back);
    assert_eq!(store.hit(x, y), Some(Spot::Back));
    store.activate(Spot::Back);
    assert_eq!(store.place().route, Route::Search("word".into()));
    assert_eq!(store.scroll, left);
    come_to_rest(&mut store);
    store.step_pages(NavButton::Forward);
    assert_eq!(store.place().route, Route::App(id("app30")));
}

#[test]
fn at_rest_nothing_moves_and_nothing_is_drawn() {
    let mut store = found(&["one"]);
    store.drawn();
    assert!(!store.moves() && !store.damage.is_dirty());
    let (x, y) = at(&store, Spot::Tab(3));
    store.point(x, y);
    assert!(!store.damage.is_dirty(), "being over a row changes nothing");
}

#[test]
fn an_app_on_its_way_shows_a_ring_until_it_is_here() {
    let mut store = found(&["one", "two"]);
    let one = id("one");
    assert_eq!(store.shop.button(&one), ButtonFace::Get);
    let press = piece(&store, &Act::Press(one.clone()));
    store.activate(press);
    assert_eq!(store.shop.button(&one), ButtonFace::Busy(Work::Waiting));
    assert!(store.goes_round());
    store.learn(Told::Work(one.clone(), Work::Coming(0.4)));
    come_to_rest(&mut store);
    assert!(!store.moves(), "a ring that fills waits for the next part");
    // A second press stops it.
    let job = store.jobs[&one].clone();
    store.press(&one);
    assert!(job.stop.load(Ordering::Relaxed));

    store.learn(Told::Done { app: one.clone(), deed: Deed::Get, failure: None, held: Held::default() });
    assert_eq!(store.shop.button(&one), ButtonFace::Busy(Work::Placing));
    let here = Local { app: app("one"), here: Here::default(), known: true };
    store.learn(Told::Here(vec![here], Vec::new()));
    assert!(matches!(store.shop.button(&one), ButtonFace::Open | ButtonFace::Kept));
    store.rebuild();
    come_to_rest(&mut store);
}

#[test]
fn what_the_maker_asks_is_answered_by_the_user() {
    let mut store = found(&["one"]);
    let one = id("one");
    store.press(&one);
    let wanted = vec![store_winget::Agreement { label: "Terms".into(), text: "Be kind.".into(), url: String::new() }];
    store.learn(Told::Done { app: one.clone(), deed: Deed::Get, failure: Some(Failure::Agreements(wanted)), held: Held::default() });
    assert_eq!(store.shop.button(&one), ButtonFace::Get, "nothing is accepted on its own");
    let Some(Modal::Question { text, then: Some(then), .. }) = store.modals.pop_front() else { panic!("it asks") };
    assert!(text.contains("Be kind."));
    store.run(then);
    assert!(store.jobs[&one].accepted);
}

#[test]
fn an_installer_that_gives_up_tells_who_is_in_its_way() {
    let mut store = found(&["one"]);
    let one = id("one");
    let mut told = |itself, others: &[&str]| {
        store.press(&one);
        let held = Held { itself, others: others.iter().map(|name| name.to_string()).collect() };
        store.learn(Told::Done { app: one.clone(), deed: Deed::Update, failure: Some(Failure::Installer(6)), held });
        assert_eq!(store.shop.button(&one), ButtonFace::Get, "it can be tried again");
        let Some(Modal::Question { text, then: None, .. }) = store.modals.pop_front() else { panic!("it tells") };
        text
    };
    assert!(told(false, &[]).contains('6'), "nobody is: there is only the code");
    assert_eq!(told(false, &["Editor"]), "“Editor” is using its files.\nClose “Editor” and try again.");
    assert_eq!(told(true, &[]), "It is open. Close it and try again.");
    let all = "These programs are using its files:\none, Editor, Chat\nClose them and try again.";
    assert_eq!(told(true, &["Editor", "Chat"]), all);
    let crowd = told(false, &["A program with a rather long name"; 9]);
    let row = crowd.lines().nth(1).expect("a row of names");
    assert!(row.ends_with(", …") && row.chars().count() <= super::menus::ROW, "{row}");
}

#[test]
fn what_costs_money_is_never_got_here() {
    let mut store = found(&[]);
    let mut paid = app("paid");
    paid.price = Price::Paid;
    store.shop.learn(vec![paid]);
    store.begin(&id("nothing"), Deed::Remove, false);
    assert!(store.jobs.is_empty(), "what is not here is not taken out");
    assert!(matches!(store.shop.button(&id("paid")), ButtonFace::SeePrice | ButtonFace::Costs(_)));
}

#[test]
fn scrolling_moves_what_is_there_and_draws_only_the_rest() {
    let names: Vec<String> = (0..90).map(|at| format!("app{at}")).collect();
    let mut store = found(&names.iter().map(String::as_str).collect::<Vec<_>>());
    store.drawn();
    store.reduced = true;
    store.scroller.set_reduced_motion(true);
    for by in [120.0, 35.0, -60.0, 400.0] {
        store.scroll_by(by);
        store.scroller.step(0.008);
        store.scrolled();
        let (moved, rects) = store.draw_page();
        assert_eq!(moved.len(), 1);
        let drawn: i64 = rects.iter().map(|rect| i64::from(rect.width) * i64::from(rect.height)).sum();
        assert!(drawn < 1081 * 663 * 7 / 10, "{drawn} for {by}");
        let slid = store.pixels.clone();
        let whole = store.drawn();
        let other = slid.iter().zip(whole).filter(|(a, b)| a != b).count();
        assert_eq!(other, 0, "it looks as if it was drawn whole, after {by}");
    }
}

#[test]
fn the_keyboard_reaches_everything() {
    let mut store = found(&["one", "two"]);
    let none = WinModifiers::default();
    let stops = store.stops();
    assert!(stops.contains(&Spot::Mine) && stops.contains(&piece(&store, &Act::Press(id("two")))));
    let mut seen = HashSet::new();
    for _ in 0..stops.len() {
        store.key(0x09, none);
        seen.insert(format!("{:?}", if store.typing { Some(Spot::Search) } else { store.ring }));
    }
    assert_eq!(seen.len(), stops.len(), "Tab goes once through all");
    store.key(0x1B, none);
    store.put_ring(piece(&store, &Act::Go(Route::App(id("two")))));
    store.key(0x0D, none);
    assert_eq!(store.place().route, Route::App(id("two")));
    store.key(0x25, WinModifiers { alt: true, ..none });
    assert_eq!(store.place().route, Route::Search("word".into()));
    store.key(u16::from(b'3'), WinModifiers { ctrl: true, ..none });
    assert_eq!(store.tab, 2);
    store.key(u16::from(b'F'), WinModifiers { ctrl: true, ..none });
    assert!(store.typing);
}

#[test]
fn a_package_known_by_its_family_keeps_its_page_when_it_gets_a_name() {
    let mut store = store(1081, 663, 1.0, true, Language::EnUs);
    let family = id("Some.App_8wekyb3d8bbwe");
    store.go(Route::App(family.clone()));
    let page = Box::new((app("9NAME"), Details::default()));
    store.learn(Told::Answer(Ask::Page(family), Some(Answer::Page(page))));
    assert_eq!(store.place().route, Route::App(id("9NAME")));
}

#[test]
fn without_the_internet_it_says_so_and_tries_again() {
    let mut store = store(1081, 663, 1.0, true, Language::EnUs);
    let asked: Vec<Ask> = store.page.pieces.iter().filter_map(|piece| piece.ask.clone()).collect();
    assert!(!asked.is_empty());
    asked.into_iter().for_each(|ask| {
        store.learn(Told::Answer(ask, None));
    });
    store.rebuild();
    let again = piece(&store, &Act::Retry);
    store.activate(again);
    assert!(!store.cut_off && store.failed.is_empty());
}

#[test]
fn the_menus_do_what_they_say() {
    let mut store = found(&["one"]);
    store.go(Route::App(id("one")));
    let menus = store.app_menus();
    testing::assert_sound(&menus);
}

#[test]
fn the_right_button_asks_for_the_menu_of_the_app_under_it() {
    let mut store = found(&["one"]);
    store.ask_menu(4.0, 400.0);
    assert!(store.modals.is_empty(), "no app is there");
    let (x, y) = at(&store, piece(&store, &Act::Press(id("one"))));
    store.ask_menu(x, y);
    let Some(Modal::Menu { commands, at, .. }) = store.modals.front() else { panic!("it has a menu") };
    assert_eq!(*at, (x, y));
    assert!(matches!(&commands[0], Command::Press(app) if *app == id("one")));
}

#[test]
fn it_opens_where_it_was_left_unless_that_is_gone() {
    let area = ScreenRect::new(0, 0, 1920, 1040);
    let here = MonitorMetrics { screen_rect: ScreenRect::new(0, 0, 1920, 1080), work_area: area, dpi_scale: 1.0 };
    let kept = ScreenRect::new(200, 100, 1100, 700);
    assert_eq!(opening_rect(Some(kept), &[area], here), kept);
    let gone = ScreenRect::new(4000, 100, 1100, 700);
    assert_eq!(opening_rect(Some(gone), &[area], here), ScreenRect::new(419, 188, 1081, 663));
}

#[test]
fn what_was_learned_is_drawn_without_the_rest_of_the_page() {
    let names: Vec<String> = (0..12).map(|at| format!("app{at}")).collect();
    let mut store = found(&names.iter().map(String::as_str).collect::<Vec<_>>());
    store.drawn();
    let page = |name: &str, stars: u32| {
        let mut details = Details { text: "What it is.".into(), ..Details::default() };
        details.stars.average = 4.5;
        details.stars.each = [stars; 5];
        Told::Answer(Ask::Page(id(name)), Some(sources::Answer::Page(Box::new((app(name), details)))))
    };
    let here = Local { app: app("app1"), here: Here { version: "1".into(), newer: Some("2".into()) }, known: true };
    let told = [page("app0", 9000), page("app3", 12), Told::Here(vec![here], Vec::new()), page("app11", 5)];
    for (at, told) in told.into_iter().enumerate() {
        let faces = store.faces();
        assert!(store.learn(told));
        store.renew(&faces);
        assert!(!store.damage.full, "{at}: not all of it changed");
        store.draw_page();
        let drawn = store.pixels.clone();
        assert!(drawn == store.drawn(), "{at}: the window is as if all of it had been drawn");
    }
}

#[test]
fn what_comes_while_a_page_moves_waits_for_it() {
    let mut store = found(&["one", "two"]);
    store.drawn();
    store.go(Route::App(id("one")));
    store.draw_passing();
    let passing = store.passing.as_ref().expect("it comes from the side");
    assert!(passing.holds());
    store.learn(Told::Picture(Want::Logo(id("two"), 40), None));
    assert!(!store.damage.full, "a picture does not draw the page again");
}

#[test]
fn a_page_scrolls_while_it_comes_in_and_while_it_comes_back() {
    let names: Vec<String> = (0..90).map(|at| format!("app{at}")).collect();
    for back in [false, true] {
        let mut store = found(&names.iter().map(String::as_str).collect::<Vec<_>>());
        store.scroller.set_reduced_motion(true);
        store.drawn();
        if back {
            store.go(Route::App(id("app30")));
            store.passing = None;
            store.drawn();
            store.step_pages(NavButton::Back);
        } else {
            store.go(Route::Story("livres".into()));
        }
        let mut now = Instant::now();
        assert!(store.passing.is_some());
        store.draw_passing();
        for by in [90.0, 40.0, -30.0] {
            let before = store.scroll;
            store.scroll_by(by);
            now += Duration::from_millis(8);
            store.step(now);
            assert!(store.scroll != before, "it scrolls while it moves");
            store.draw_passing();
            let whole = store.layer();
            assert!(store.passing.as_ref().is_some_and(|passing| passing.live == whole), "and that is seen, after {by}");
        }
        while store.passing.is_some() {
            now += Duration::from_millis(8);
            store.step(now);
        }
        assert!(!store.damage.full, "it is not drawn again when it is there");
        let (moved, rects) = store.draw_page();
        assert_eq!((moved.len(), rects), (0, vec![ScreenRect::new(0, 0, store.width as i32, store.height as i32)]));
        let last = store.pixels.clone();
        assert!(last == store.drawn(), "nothing jumps when it is there");
    }
}

#[test]
fn what_comes_while_something_moves_is_drawn_with_its_next_frame() {
    let mut store = found(&["one", "two"]);
    store.drawn();
    assert!(!store.waits_for_its_frame(store.moves()), "nothing moves: it is drawn at once");
    store.go(Route::App(id("one")));
    assert!(!store.waits_for_its_frame(store.moves()), "a click is seen at once");
    store.draw_passing();
    store.step(Instant::now());
    assert!(store.waits_for_its_frame(store.moves()));
    store.ticked = true;
    assert!(!store.waits_for_its_frame(store.moves()), "this is the frame");
}

#[test]
fn a_page_that_leaves_is_the_one_that_was_on_the_window() {
    let mut store = found(&["one", "two", "three"]);
    store.drawn();
    let (kept, drawn) = (store.kept(), store.layer());
    assert!(kept == drawn);
}

#[test]
fn a_large_window_is_filled_and_nothing_leaves_it() {
    for wide in [1000, 1081, 1366, 1920, 2560] {
        let mut store = store(wide, 1040, 1.0, true, Language::PtBr);
        for route in (0..TABS).map(Route::Tab).chain([Route::Mine, Route::Story("codigo".into())]) {
            store.go(route.clone());
            store.passing = None;
            let of_page = store.page.pieces.iter().filter(|piece| piece.shelf.is_none());
            let right = of_page.chain(&store.page.still).map(|piece| piece.at.right()).fold(0.0, f32::max);
            assert!(right <= wide as f32, "{route:?} at {wide}: {right}");
            let story = matches!(route, Route::Story(_));
            assert!(!story || right > wide as f32 * 0.88, "{route:?} at {wide}: {right}");
        }
    }
}
