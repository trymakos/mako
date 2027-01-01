//! What the widgets look like with something on them: the previews of the gallery, and the pictures
//! the tests leave to be looked at.

use std::rc::Rc;

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use shell_core::calendar::cities::{SAMPLE_CITIES, SAMPLE_WEATHER_CITY, find_city};
use shell_core::calendar::date::{Date, Weekday, month_grid};
use shell_core::calendar::text::{day_and_month, long_date};
use shell_core::calendar::calendar_strings;
use shell_core::i18n::{fill, ui_strings};
use shell_core::sonari::start::focus::Focus;
use shell_core::sonari::start::habits::Habit;
use shell_core::sonari::start::qr::code_of;
use shell_core::sonari::start::rates::money;
use shell_core::sonari::start::sun::{Moon, SunDay};
use shell_core::sonari::start::units::number;
use shell_core::sonari::start::weather::Sky;
use shell_core::sonari::start::{Kind, Todo};
use shell_core::{BatteryStatus, IconBitmap, Language, PowerMode, SonariStrings};

use super::days::{DayView, focus_view, habits_view, is_south, moon_view, sun_view, year_view};
use super::machine::{activity_view, battery_view, storage_view};
use super::tools::{ToolView, TurnedView, units_view};
use super::{ClockView, MediaView, View, WeatherView};
use crate::sonari::pages::Entry;

/// The number of [`picture`] among those of the photo widgets.
pub(in crate::sonari) const PICTURE: u64 = u64::MAX;

/// What a widget of `kind` shows in its preview; `None` for those that list what Sonari has, which
/// show that.
pub(in crate::sonari) fn view(kind: Kind, t: &SonariStrings, lang: Language, today: Date) -> Option<View> {
    let (ui, cal) = (ui_strings(lang), calendar_strings(lang));
    let city = |name: &str| find_city(name).map(|c| c.name(lang).to_string()).unwrap_or_default();
    let month = |date: Date| ui.months_full[usize::from(date.month.clamp(1, 12)) - 1].to_string();
    // As the clocks in the shops stand.
    let clock = |hour: u8, name: String, detail: String| ClockView { hour, minute: 10, second: Some(36), text: format!("{hour}:10"), detail, short: String::new(), name };
    Some(match kind {
        Kind::Search => View::Plain,
        Kind::Monitor => View::Monitor([
            (t.monitor_memory.into(), "512 MB".into()),
            (t.monitor_processes.into(), "9".into()),
            (t.monitor_cpu.into(), format!("1{}2%", t.decimal_mark)),
            (t.monitor_frames.into(), fill(t.monitor_per_second, &[&"60"])),
        ]),
        Kind::Clock => View::Clock { hands: false, now: ClockView { second: None, short: day_and_month(today, ui, cal), ..clock(10, String::new(), long_date(today, ui, cal)) } },
        Kind::World => View::World(
            SAMPLE_CITIES.iter().zip([7, 12, 21, 13]).map(|(name, hour)| ClockView { second: None, ..clock(hour, city(name), cal.today.to_string()) }).collect(),
        ),
        Kind::Date => View::Date { weekday: ui.weekdays_full[usize::from(today.weekday().index())].to_string(), day: today.day.to_string(), month: month(today) },
        Kind::Calendar => View::Calendar {
            title: month(today),
            then: month(today.first_of_month().add_months(1)),
            days: std::array::from_fn(|n| ui.weekdays_letter[n]),
            grid: Box::new(month_grid(today.year, today.month, Weekday::Sunday)),
            month: today.month,
            today,
        },
        Kind::Countdown => {
            let day = today.add_days(42);
            View::Countdown {
                name: t.widget_sample_event.into(),
                number: "42".into(),
                unit: t.widget_days_left.into(),
                date: format!("{}, {}", day_and_month(day, ui, cal), day.year),
            }
        }
        Kind::Timer => View::Timer { text: "3:20".into(), gone: 0.34, running: true, over: false },
        Kind::Stopwatch => View::Stopwatch { text: "1:07".into(), running: true, fresh: false },
        Kind::Note => View::Note { text: t.widget_sample_note.into(), hint: String::new(), at: None },
        Kind::Todos => View::Todos {
            items: [(t.widget_sample_todo_1, true), (t.widget_sample_todo_2, false), (t.widget_sample_todo_3, false)]
                .map(|(text, done)| Todo { text: text.into(), done })
                .to_vec(),
            hint: t.widget_add_todo.into(),
            writing: None,
        },
        Kind::Photo | Kind::Slides => View::Photo { picture: Some(PICTURE), hint: String::new() },
        Kind::Computer => View::Computer { cells: [(t.monitor_cpu.into(), "24%".into(), 0.24), (t.monitor_memory.into(), "58%".into(), 0.58)] },
        Kind::Media => View::Media(MediaView {
            active: true,
            playing: true,
            title: t.widget_sample_song.into(),
            artist: t.widget_sample_artist.into(),
            cover: PICTURE,
        }),
        Kind::Weather => View::Weather(WeatherView {
            city: city(SAMPLE_WEATHER_CITY),
            degrees: "27\u{00B0}".into(),
            sky: Sky::Partly,
            said_sky: t.sky_partly.into(),
            range: fill(t.widget_weather_range, &[&"30\u{00B0}", &"22\u{00B0}"]),
            hours: [(13, Sky::Clear, 28), (14, Sky::Clear, 29), (15, Sky::Partly, 30), (16, Sky::Partly, 29), (17, Sky::Rain, 27), (18, Sky::Cloudy, 26), (19, Sky::Cloudy, 25)]
                .map(|(hour, sky, degrees)| (hour.to_string(), sky, format!("{degrees}\u{00B0}")))
                .to_vec(),
            said: String::new(),
        }),
        Kind::Groups => View::Rows {
            title: t.groups_title.into(),
            entries: [(t.widget_sample_group_1, 4), (t.widget_sample_group_2, 7)]
                .map(|(name, count)| Entry { title: name.into(), detail: fill(t.widget_group_pages, &[&count]), ..Entry::default() })
                .to_vec(),
            nothing: String::new(),
        },
        Kind::Feed => View::Rows {
            title: t.widget_name_feed.into(),
            entries: [t.widget_sample_news_1, t.widget_sample_news_2, t.widget_sample_news_3].map(|title| Entry::new(title, "https://example.com/")).to_vec(),
            nothing: String::new(),
        },
        Kind::Activity => {
            let days = std::array::from_fn(|n| [14, 22, 9, 31, 26, 40, 18][n % 7] + (n as u32 * 5) % 11);
            View::Machine(activity_view(t, &days, today.to_days(), &ui.weekdays_letter))
        }
        Kind::Sun => {
            let here = SunDay { over: Some((366.0, 1074.0)), noon: 720.0, up: true };
            View::Day(DayView::Sun(sun_view(t, &city(SAMPLE_WEATHER_CITY), here, 10.2, 0.0, true)))
        }
        Kind::Moon => View::Day(moon_view(t, lang, Moon { part: 0.3 }, is_south())),
        Kind::Year => View::Day(year_view(t, ui, lang, today)),
        Kind::Focus => View::Day(focus_view(t, &Focus { left: Some(16 * 60_000), done: 3, day: today.to_days(), ..Focus::default() }, 0, today.to_days())),
        Kind::Habits => {
            let done: [(&str, &[i64]); 3] = [(t.widget_sample_habit_1, &[0, 1, 2, 3, 5]), (t.widget_sample_habit_2, &[1, 3, 4]), (t.widget_sample_habit_3, &[0, 1, 2, 4, 6])];
            let habits = done.map(|(name, days)| {
                let mut habit = Habit::new(name);
                days.iter().for_each(|ago| habit.turn(today.to_days() - ago));
                habit
            });
            View::Day(DayView::Habits(habits_view(t, &habits, today.to_days(), &ui.weekdays_letter, t.habit_add.into(), None)))
        }
        Kind::Calculator => View::Tool(ToolView::Sum { asked: "12 \u{00D7} 4 + 6".into(), came: "54".into(), hint: String::new(), writing: None }),
        Kind::Convert => View::Tool(ToolView::Turned(units_view("5", "km", "mi", t.decimal_mark, String::new(), None))),
        Kind::Currency => View::Tool(ToolView::Turned(TurnedView {
            amount: "100".into(),
            from: "USD".into(),
            to: "EUR".into(),
            came: money(92.0, t.decimal_mark),
            table: [1.0, 5.0, 10.0, 20.0, 50.0, 100.0, 500.0, 1000.0].map(|n| (number(n, t.decimal_mark), money(n * 0.92, t.decimal_mark))).to_vec(),
            note: fill(t.rates_of, &[&day_and_month(today, ui, cal)]),
            ..TurnedView::default()
        })),
        Kind::Qr => View::Tool(ToolView::Qr { code: code_of("https://example.com").map(Rc::new), text: "example.com".into(), hint: String::new(), writing: None }),
        Kind::Battery => View::Machine(battery_view(
            t,
            lang,
            &BatteryStatus { present: true, percent: 78, ac_online: false, charging: false, remaining_secs: Some(4 * 3600 + 20 * 60), power_mode: PowerMode::Balanced },
        )),
        Kind::Storage => View::Machine(storage_view(t, lang, &[("C:".into(), 512 << 30, 180 << 30), ("D:".into(), 1024 << 30, 610 << 30)])),
        Kind::Favorites | Kind::Folder | Kind::Shortcut | Kind::Frequent | Kind::Closed | Kind::Reading | Kind::Tabs | Kind::Downloads | Kind::Privacy | Kind::History => return None,
    })
}

/// A picture for the photo widgets' previews: hills under an evening sky.
pub(in crate::sonari) fn picture() -> IconBitmap {
    const W: usize = 480;
    const H: usize = 480;
    let mut pixels = vec![0u32; W * H];
    let (w, h) = (W as f32, H as f32);
    let mut canvas = Canvas::new(&mut pixels, W, H);
    canvas.fill_rounded_gradient(RectF::new(0.0, 0.0, w, h), 0.0, 0xFF_3E4C8F, 0xFF_FFB27A);
    canvas.fill_circle(w * 0.66, h * 0.50, 46.0, 0xFF_FFE9C2);
    for (n, argb) in [0xFF_B0698A, 0xFF_6C4C7C, 0xFF_33305A].into_iter().enumerate() {
        let n = n as f32;
        let top = move |x: f32| h * (0.58 + n * 0.13) + ((x / w * (4.0 + n) + n * 2.1).sin() * 0.05 + (x / w * (9.0 - n * 2.0) + n).sin() * 0.022) * h;
        canvas.fill_sdf(RectF::new(0.0, h * 0.4, w, h * 0.6), argb, |x, y| (top(x) - y) * 0.9);
    }
    IconBitmap::new(W as u32, H as u32, pixels)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use mako_ui::tokens::ThemeTokens as Palette;
    use shell_core::sonari::privacy::Summary;
    use shell_core::sonari::start::{Material, Size, WidgetLook};
    use shell_core::{Appearance, ScreenRect, sonari_strings_in};
    use shell_ports::FontSourcePort;

    use super::super::draw::{DARK_EDGE, LIGHT_EDGE, PageLook};
    use super::super::sections::Report;
    use super::super::{Laid, StartData, start_geometry};
    use super::*;
    use crate::finder_fonts::Win32FontSource;
    use crate::glass_plate::GlassPlate;
    use crate::mac_menu::Access;
    use crate::sonari::pages::StartLayer;
    use crate::sonari::scene::Scene;
    use crate::sonari::start_backdrop::{Glass, slabs};

    /// Every kind of widget, at each of its sizes, `look`ing so.
    fn gallery(lang: Language, look: WidgetLook, kinds: &[Kind], width: f32) -> StartData {
        let t = sonari_strings_in(lang);
        let today = Date::new(2026, 12, 22);
        let sites = ["Wikipedia", "Weather", "Rust Documentation", "Recipes", "Maps", "Music", "The Long Read of the Week", "Forum", "Photos"];
        let list = |count: usize| {
            sites.iter().cycle().take(count).map(|n| Entry { detail: format!("{}.org", n.to_lowercase().replace(' ', "")), ..Entry::new(n, &format!("https://{}.org", n.to_lowercase().replace(' ', ""))) }).collect::<Vec<_>>()
        };
        let plain = |count: usize| list(count).into_iter().map(|e| Entry { detail: String::new(), ..e }).collect::<Vec<_>>();
        let mut data = StartData { favorites: plain(7), frequent: plain(9), reading: list(6), closed: plain(6), shortcut: true, laid: Laid::Exactly, ..StartData::default() };
        let (mut x, mut y, mut line) = (16.0f32, 16.0f32, 0.0f32);
        for &kind in kinds {
            for size in Size::ALL {
                let (w, h) = kind.size(size);
                let (w, h) = (w as f32, h as f32);
                if x + w > width {
                    (x, y, line) = (16.0, y + line + 16.0, 0.0);
                }
                let own = view(kind, t, lang, today).unwrap_or_else(|| match kind {
                    Kind::Shortcut => View::Shortcut((size != Size::M).then(|| plain(1).remove(0))),
                    Kind::Folder => View::Tiles { title: t.widget_folder.into(), entries: plain(5), nothing: String::new() },
                    Kind::Tabs => View::Rows { title: t.widget_tabs.into(), entries: plain(5), nothing: String::new() },
                    Kind::Downloads => View::Rows { title: t.downloads_title.into(), entries: list(3).into_iter().map(|e| Entry { url: String::new(), ..e }).collect(), nothing: String::new() },
                    Kind::History => View::Rows { title: t.widget_name_history.into(), entries: plain(9), nothing: String::new() },
                    Kind::Privacy => View::Privacy(Report::new(&Summary { trackers: 37, sites: 52, sites_with: 41, most: Some(("tracker.example".into(), 18)) }, t)),
                    _ => View::Plain,
                });
                let mut item = super::super::tests::item(data.items.len() as u64 + 1, kind, own);
                if size == Size::S && kind == Kind::Clock && let View::Clock { hands, now } = &mut item.view {
                    (*hands, now.second) = (true, Some(36));
                }
                item.place = RectF::new(x - (width * 0.5).round(), y, w, h);
                item.look = look;
                data.items.push(item);
                x += w + 16.0;
                line = line.max(h);
            }
        }
        data
    }

    /// Every widget on glass over the picture `MAKO_PLATE_PICTURE`, left in `MAKO_PLATE_DIR`:
    /// `cargo test --release -p platform-windows --lib sonari_widgets_snapshot -- --ignored`
    #[test]
    #[ignore = "writes PNG snapshots for manual review"]
    fn sonari_widgets_snapshot() {
        let (Some(dir), Some(from)) = (std::env::var_os("MAKO_PLATE_DIR"), std::env::var_os("MAKO_PLATE_PICTURE")) else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let photo = crate::sonari::decode_picture(&std::fs::read(from).unwrap(), 3840).expect("a picture");
        let mut plate = GlassPlate::default();
        let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
        let (icons, pictures) = (HashMap::new(), HashMap::from([(PICTURE, picture())]));
        let looks = |material: Material, tint: Option<u32>| WidgetLook { material: Some(material), tint, ..WidgetLook::default() };
        /// The file's name, the scale, dark, the language, the look, the widgets and the page's width.
        type Shot = (String, f32, bool, Language, WidgetLook, &'static [Kind], f32);
        let shots: Vec<Shot> = {
            let mut shots: Vec<Shot> = Vec::new();
            for (part, kinds) in Kind::ALL.chunks(8).enumerate() {
                for dark in [true, false] {
                    shots.push((format!("all{part}-{}", if dark { "dark" } else { "light" }), 1.0, dark, Language::PtBr, WidgetLook::default(), kinds, 1880.0));
                }
                shots.push((format!("all{part}-dark-15"), 1.5, true, Language::EnUs, WidgetLook::default(), kinds, 1880.0));
                shots.push((format!("all{part}-light-20"), 2.0, false, Language::PtBr, WidgetLook::default(), kinds, 1880.0));
            }
            let few: &[Kind] = &[Kind::Clock, Kind::Todos, Kind::Weather, Kind::Media, Kind::Computer];
            for (name, look) in [("clear", looks(Material::Clear, None)), ("tinted", looks(Material::Tinted, Some(0xFF_6B5E))), ("frosted", looks(Material::Tinted, None)), ("solid", looks(Material::Solid, None)), ("bare", looks(Material::Bare, None))] {
                for dark in [true, false] {
                    shots.push((format!("look-{name}-{}", if dark { "dark" } else { "light" }), 1.0, dark, Language::PtBr, look, few, 1880.0));
                }
            }
            // Only the pages with one kind, where that is what is looked at: `MAKO_PLATE_KIND=World`.
            if let Ok(only) = std::env::var("MAKO_PLATE_KIND") {
                shots.retain(|shot| shot.5.iter().any(|kind| format!("{kind:?}") == only));
            }
            shots
        };
        for (name, s, dark, lang, look, kinds, width) in shots {
            let data = gallery(lang, look, kinds, width);
            let tall = data.items.iter().map(|i| i.place.bottom()).fold(0.0, f32::max) + 16.0;
            let (w, h) = ((width * s) as usize, (tall * s) as usize);
            let area = RectF::new(0.0, 0.0, w as f32, h as f32);
            let geom = start_geometry(area, s, &data, 0.0);
            let mut behind = vec![0u32; w * h];
            let k = (w as f32 / photo.width as f32).max(h as f32 / photo.height as f32);
            let (cw, ch) = (photo.width as f32 * k, photo.height as f32 * k);
            let mut canvas = Canvas::new(&mut behind, w, h);
            canvas.blit_bitmap(&photo, RectF::new((w as f32 - cw) * 0.5, (h as f32 - ch) * 0.5, cw, ch), 1.0);
            canvas.fill_rect(area, if dark { 0x4F_000000 } else { 0x38_FFFFFF });
            plate.put_behind(&behind, w, s).unwrap();
            let glass = Glass { pieces: geom.pieces(&data), scale: s, access: Access::default() };
            let (told, laid) = slabs(&glass, dark);
            plate.draw(&mut behind, &told, &laid, &[ScreenRect::new(0, 0, w as i32, h as i32)]).unwrap();
            let palette = Palette::from_appearance(&Appearance::default(), dark);
            let cover = pictures.get(&PICTURE);
            let drawn = IconBitmap::new(w as u32, h as u32, behind.clone());
            let rects: Vec<_> = geom.panels.iter().map(|p| (p.rect, None)).collect();
            let inks = geom.panels.iter().map(|p| p.id).zip(crate::sonari::widgets::draw::unders(&drawn, &rects, dark, if dark { DARK_EDGE } else { LIGHT_EDGE })).collect();
            let look = PageLook { strings: sonari_strings_in(lang), palette: &palette, scale: s, icons: &icons, pictures: &pictures, cover, credit: None, inks: Some(&inks), pressed: None, links: [0.0; 5] };
            scene.draw_start(&mut Canvas::new(&mut behind, w, h), area, &geom, &data, None, &look, StartLayer::Middle);
            let rgb: Vec<u8> = behind.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            std::fs::write(dir.join(format!("{name}.png")), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }

    /// Whatever it is pulled to, a widget is drawn: none has sizes that only work together.
    #[test]
    fn every_kind_is_drawn_as_wide_and_as_low_as_it_can_be_pulled() {
        let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
        let (icons, pictures) = (HashMap::new(), HashMap::from([(PICTURE, picture())]));
        let looks = [WidgetLook::default(), WidgetLook { material: Some(Material::Bare), ..WidgetLook::default() }];
        for (n, kind) in Kind::ALL.into_iter().enumerate() {
            let ((lw, lh), (mw, mh)) = (kind.least(), kind.most());
            // A page narrower than the least there is makes it narrower too.
            for (w, h) in [(lw, lh), (lw, mh), (mw, lh), (mw, mh), (40, lh), (40, mh)] {
                let s = if n % 2 == 0 || w * h > 120_000 { 1.0 } else { 2.0 };
                let mut data = gallery(Language::PtBr, looks[n % 2], &[kind], 1880.0);
                for mut item in std::mem::take(&mut data.items).into_iter().take(2) {
                    item.place = RectF::new(-(w as f32) * 0.5, 0.0, w as f32, h as f32);
                    data.items = vec![item];
                    let (pw, ph) = ((w.max(200) as f32 * s) as usize, (h as f32 * s) as usize);
                    let area = RectF::new(0.0, 0.0, pw as f32, ph as f32);
                    let geom = start_geometry(area, s, &data, 0.0);
                    let palette = Palette::from_appearance(&Appearance::default(), n % 2 == 0);
                    let look = PageLook { strings: sonari_strings_in(Language::PtBr), palette: &palette, scale: s, icons: &icons, pictures: &pictures, cover: None, credit: None, inks: None, pressed: None, links: [0.0; 5] };
                    let mut pixels = vec![0u32; pw * ph];
                    scene.draw_start(&mut Canvas::new(&mut pixels, pw, ph), area, &geom, &data, None, &look, StartLayer::Middle);
                }
            }
        }
    }

    /// The clocks of the world and what is measured are whole at every size there is to choose, in
    /// every language.
    #[test]
    fn what_is_measured_is_told_whole() {
        let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
        let (icons, pictures) = (HashMap::new(), HashMap::new());
        let palette = Palette::from_appearance(&Appearance::default(), true);
        let mut cut = Vec::new();
        for lang in Language::ALL {
            for s in [1.0f32, 1.25, 1.5, 2.0] {
                let data = gallery(lang, WidgetLook::default(), &[Kind::Monitor, Kind::World, Kind::Computer], 1880.0);
                let tall = data.items.iter().map(|i| i.place.bottom()).fold(0.0, f32::max) + 16.0;
                let (w, h) = ((1880.0 * s) as usize, (tall * s) as usize);
                let area = RectF::new(0.0, 0.0, w as f32, h as f32);
                let geom = start_geometry(area, s, &data, 0.0);
                let look = PageLook { strings: sonari_strings_in(lang), palette: &palette, scale: s, icons: &icons, pictures: &pictures, cover: None, credit: None, inks: None, pressed: None, links: [0.0; 5] };
                scene.text.watch_cut();
                scene.draw_start(&mut Canvas::new(&mut vec![0u32; w * h], w, h), area, &geom, &data, None, &look, StartLayer::Middle);
                cut.extend(scene.text.take_cut().into_iter().map(|words| format!("{lang:?} at {s}: {words}")));
            }
        }
        assert!(cut.is_empty(), "{cut:#?}");
    }

    #[test]
    fn every_kind_has_a_preview_in_both_languages() {
        for lang in [Language::EnUs, Language::PtBr] {
            for kind in Kind::ALL {
                let listed = matches!(kind, Kind::Favorites | Kind::Folder | Kind::Shortcut | Kind::Frequent | Kind::Closed | Kind::Reading | Kind::Tabs | Kind::Downloads | Kind::Privacy | Kind::History);
                assert_eq!(view(kind, sonari_strings_in(lang), lang, Date::new(2026, 1, 1)).is_none(), listed, "{kind:?}");
            }
        }
    }
}
