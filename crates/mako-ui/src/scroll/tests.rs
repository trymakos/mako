//! The curves against what was filmed on the Mac (macOS 26.7.5 at 60 Hz): the time in milliseconds
//! and where the content was, in points.

use super::*;
use crate::geom::RectF;

const FRAME: f32 = 1.0 / 120.0;

fn scroller(content: f32, view: f32, at: f32) -> SmoothScroller {
    let mut scroller = SmoothScroller::new();
    scroller.set_bounds(content, view);
    scroller.jump_to(at);
    scroller
}

fn settle(scroller: &mut SmoothScroller) -> usize {
    (0..2000).take_while(|_| scroller.step(FRAME)).count()
}

/// How far `curve`, of the seconds since it began, is from what was `seen`: the mean and the worst.
/// Nobody knows when within a frame the Mac began, so it may begin up to `slack` ms sooner.
fn error(seen: &[(f32, f32)], slack: usize, curve: impl Fn(f32) -> f32) -> (f32, f32) {
    let tries = (0..=slack * 2).map(|half| {
        let began = seen[0].0 - half as f32 * 0.5;
        let far = |&(at, y): &(f32, f32)| (curve((at - began) / 1000.0) - y).abs();
        let mean = (seen.iter().map(|now| far(now).powi(2)).sum::<f32>() / seen.len() as f32).sqrt();
        (mean, seen.iter().map(far).fold(0.0, f32::max))
    });
    tries.min_by(|one, other| one.0.total_cmp(&other.0)).unwrap()
}

/// Where a scroller is after a time, whatever the length of its frames.
fn after(mut scroller: SmoothScroller, seconds: f32, frame: f32) -> f32 {
    let frames = (seconds / frame) as usize;
    for _ in 0..frames {
        scroller.step(frame);
    }
    scroller.step(seconds - frames as f32 * frame);
    scroller.offset()
}

#[test]
fn a_wheel_grows_as_the_macs_for_the_same_turns_and_only_a_little() {
    // Milliseconds, and the lines the Mac made of the notch that came then.
    let uneven: [&[(f64, f32)]; 2] = [
        &[
            (0.0, 0.0017), (75.0, 0.4606), (97.0, 2.4095), (207.0, 2.4385), (215.0, 4.3170), (230.0, 5.6519),
            (245.0, 6.3514), (320.0, 6.4949), (328.0, 7.6966), (363.0, 8.0554), (371.0, 8.1832), (386.0, 8.8373),
            (496.0, 8.1192), (606.0, 7.2778), (621.0, 7.2778), (656.0, 7.6259), (671.0, 7.5643), (781.0, 6.9219),
        ],
        &[
            (0.0, 0.0017), (15.0, 1.0100), (50.0, 3.5345), (58.0, 5.5183), (168.0, 5.2213), (176.0, 6.1545),
            (211.0, 6.6523), (219.0, 7.3380), (241.0, 8.4861), (291.0, 8.1648), (401.0, 7.4943), (423.0, 7.3726),
            (438.0, 8.2198), (488.0, 7.8390), (510.0, 7.9559), (525.0, 7.8928), (560.0, 7.7765), (635.0, 7.5555),
        ],
    ];
    for turns in uneven {
        let mut pace = WheelPace::default();
        for &(at, mac) in turns {
            let lines = pace.lines(at, -1.0);
            assert!((lines + ours(mac)).abs() < 0.0002, "{at} ms: {lines}, and {mac} on the Mac");
        }
    }
}

#[test]
fn a_wheel_that_turns_evenly_grows_as_the_macs() {
    for (gap, mac) in [(5.0, 9.62), (10.0, 9.42), (20.0, 8.95), (30.0, 8.49), (40.0, 7.77), (60.0, 6.41), (80.0, 4.57), (100.0, 2.00), (130.0, 0.45), (150.0, 0.1), (400.0, 0.1)] {
        let mut pace = WheelPace::default();
        let lines = (0..20).map(|turn| pace.lines(turn as f64 * gap, 1.0)).last().unwrap();
        assert!((lines - ours(mac)).abs() < 0.006, "{lines} lines each {gap} ms, and {mac} on the Mac");
    }
}

#[test]
fn a_notch_goes_as_far_as_in_windows_and_a_fast_wheel_does_not_fly() {
    for gap in [1000.0, 300.0, 150.0, 110.0] {
        let mut pace = WheelPace::default();
        for turn in 0..12 {
            assert_eq!(pace.lines(turn as f64 * gap, 1.0), 3.0, "notch {turn}, each {gap} ms");
        }
    }
    // However fast, no more than half as far again; and never less for turning faster.
    let mut last = 0.0;
    for gap in [80.0, 40.0, 20.0, 8.0, 1.0] {
        let mut pace = WheelPace::default();
        let lines = (0..60).map(|turn| pace.lines(turn as f64 * gap, 1.0)).last().unwrap();
        assert!((3.0..=4.6).contains(&lines) && lines >= last, "{lines} lines each {gap} ms, {last} before");
        last = lines;
    }
}

#[test]
fn a_wheel_that_turns_back_or_rests_begins_again() {
    let mut pace = WheelPace::default();
    for turn in 0..8 {
        pace.lines(turn as f64 * 20.0, 1.0);
    }
    // What it did the other way is forgotten, and not that it turns fast: the Mac made 2.7689 of a
    // notch that came back after 75 ms.
    let back = pace.lines(160.0, -1.0);
    assert!((-ours(3.83)..-ours(3.81)).contains(&back), "{back}");
    // Two at the same pace go as far each. From the third on it is a turn, and goes further.
    assert_eq!(pace.lines(180.0, -1.0), back);
    assert!(pace.lines(200.0, -1.0) < back);
    assert_eq!(pace.lines(720.0, -1.0), -A_NOTCH);
    assert_eq!(pace.lines(730.0, 0.0), 0.0);
}

#[test]
fn a_fine_wheel_goes_as_far_as_one_with_notches() {
    let (mut fine, mut coarse) = (WheelPace::default(), WheelPace::default());
    let (mut parts, mut whole) = (0.0, 0.0);
    for turn in 1..=40 {
        whole += coarse.lines(turn as f64 * 40.0, 1.0);
        for part in 1..=8 {
            parts += fine.lines((turn - 1) as f64 * 40.0 + part as f64 * 5.0, 0.125);
        }
    }
    assert!((parts / whole - 1.0f32).abs() < 0.04, "{parts} and {whole}");
}

#[test]
fn a_notch_glides_for_a_moment_and_stops_at_the_ends() {
    let mut page = scroller(1000.0, 400.0, 0.0);
    let turns: [(&[Travel], f32, f32); 5] = [
        (&[Travel::Lines(3.9)], LINE, 78.0),
        (&[Travel::Lines(-3.0)], 20.0, 18.0),
        (&[Travel::Lines(-3.0)], 20.0, 0.0),
        // Two in one frame are both gone.
        (&[Travel::Lines(500.0), Travel::Lines(-1.0)], LINE, 580.0),
        (&[Travel::Pages(-1.0)], LINE, 190.0),
    ];
    for (turns, line, to) in turns {
        let from = page.offset();
        turns.iter().for_each(|turn| assert!(page.wheel(*turn, line, 1.0)));
        assert_eq!((page.offset(), page.target()), (from, to));
        // It begins with the first frame, only ever goes nearer, and has no tail.
        let (mut last, mut frames) = ((to - from).abs(), 0);
        while page.is_moving() {
            assert!(page.step(FRAME) && page.is_scrolling());
            let left = (to - page.offset()).abs();
            assert!(left < last || (left == last && frames > 0), "{left} left after {last}");
            assert_eq!(page.offset().fract(), 0.0);
            (last, frames) = (left, frames + 1);
        }
        assert_eq!(page.offset(), to);
        assert!((SETTLE / FRAME - 1.0..SETTLE / FRAME + 2.0).contains(&(frames as f32)), "{frames} frames");
        settle(&mut page);
    }
    // Nothing to scroll: whoever is under it may have the wheel.
    assert!(!scroller(300.0, 400.0, 0.0).wheel(Travel::Lines(1.0), LINE, 1.0));
}

#[test]
fn a_wheel_that_goes_on_turning_never_brakes_between_its_notches() {
    // How far apart the notches are, in milliseconds. No hand turns evenly: each is up to a quarter off.
    for (gap, least) in [(15.0, 0.8), (25.0, 0.75), (40.0, 0.7), (60.0, 0.6), (80.0, 0.45)] {
        let off = [0.0, 0.25, -0.2, 0.1, -0.25, 0.15, -0.05, 0.2, -0.1];
        let (mut page, mut pace) = (scroller(1.0e6, 400.0, 0.0), WheelPace::default());
        let (mut now, mut next, mut speeds) = (0.0f32, 0.0f32, Vec::new());
        for turn in 0..45 {
            while now < next {
                page.step(FRAME);
                now += FRAME * 1000.0;
                if turn > 15 {
                    speeds.push(page.speed());
                }
            }
            page.wheel(Travel::Lines(pace.lines(f64::from(next), 1.0)), LINE, 1.0);
            next += gap * (1.0 + off[turn % off.len()]);
        }
        let mean = speeds.iter().sum::<f32>() / speeds.len() as f32;
        let slowest = speeds.iter().copied().fold(f32::MAX, f32::min) / mean;
        assert!(slowest > least, "each {gap} ms: down to {slowest} of its speed");
        // The last one is as far as all of them, and over as soon as another would not have come.
        let to = page.target();
        let mut frames = 0;
        while page.is_moving() {
            page.step(FRAME);
            frames += 1;
        }
        assert_eq!(page.offset(), to);
        assert!(frames as f32 * FRAME < SETTLE + gap * 0.0013 + FRAME, "each {gap} ms: {frames} frames");
    }
}

#[test]
fn a_wheel_at_an_end_gets_there_and_rests() {
    let mut page = scroller(1000.0, 400.0, 500.0);
    let mut frames = 0;
    // It goes on turning long after the end, which is no reason to go on moving.
    for _ in 0..30 {
        page.wheel(Travel::Lines(9.0), LINE, 1.0);
        for _ in 0..3 {
            frames += usize::from(page.is_moving());
            page.step(FRAME);
        }
    }
    assert_eq!(page.offset(), 600.0);
    assert!(frames as f32 * FRAME < SETTLE * 1.6, "{frames} frames");
}

#[test]
fn a_wheel_stops_on_whole_pixels_and_loses_nothing() {
    let mut page = scroller(1000.0, 400.0, 0.0);
    for turn in 1..=40 {
        page.wheel(Travel::Lines(0.1), 10.0, 1.25);
        page.step(FRAME);
        assert_eq!(page.target(), (turn as f32 * 1.25 + 0.001).floor());
        assert_eq!(page.offset().fract(), 0.0);
    }
    settle(&mut page);
    assert_eq!(page.offset(), 50.0);
}

#[test]
fn a_page_turns_as_on_the_mac() {
    let mac = [
        (79.3, 8005.0), (96.2, 8023.0), (113.0, 8052.0), (129.2, 8091.0), (146.1, 8137.0), (162.6, 8188.0),
        (179.2, 8238.0), (196.0, 8286.0), (212.6, 8328.0), (229.5, 8360.0), (245.7, 8381.0), (262.8, 8390.0),
    ];
    let mut page = scroller(20_000.0, 400.0, 8000.0);
    page.page_by(1.0, 1.0);
    let (mean, worst) = error(&mac, 25, |seconds| after(page.clone(), seconds, FRAME));
    assert!(mean < 1.5 && worst < 3.5, "{mean} and {worst} px off");
    assert_eq!(after(page, 0.21, FRAME), 8390.0);
}

#[test]
fn a_page_on_top_of_another_goes_on_at_its_speed() {
    let mac = [
        (118.0, 8130.0), (134.2, 8179.0), (150.6, 8225.0), (167.2, 8272.0), (184.1, 8318.0), (201.0, 8361.0),
    ];
    let mut page = scroller(20_000.0, 400.0, 8000.0);
    page.page_by(1.0, 1.0);
    let mut from = 0.0;
    while page.offset() < 8130.0 {
        from = page.offset();
        page.step(FRAME);
    }
    let speed = page.speed();
    assert!((page.offset() - from) / FRAME > 2400.0);
    page.page_by(1.0, 1.0);
    assert!((page.speed() / speed - 1.0).abs() < 0.01, "{} after {speed}", page.speed());
    let shift = page.offset() - 8130.0;
    let (mean, worst) = error(&mac, 4, |seconds| after(page.clone(), seconds, FRAME) - shift);
    assert!(mean < 3.0 && worst < 5.0, "{mean} and {worst} px off");
}

#[test]
fn an_end_gives_way_and_comes_back_as_on_the_mac() {
    // Fingers that pulled 600 px past the end and let go there, while they still went at 2400 px/s.
    let let_go = [
        (317.8, 36.0), (350.9, 34.0), (367.5, 31.0), (384.2, 29.0), (400.9, 26.0), (417.5, 23.0), (434.5, 20.0), (451.1, 18.0),
        (467.6, 16.0), (484.3, 14.0), (500.9, 12.0), (517.6, 10.0), (534.0, 9.0), (551.1, 8.0), (567.6, 6.0),
        (601.0, 5.0), (617.4, 4.0), (634.1, 3.0), (667.5, 2.0), (717.5, 1.0),
    ];
    let mut list = scroller(1000.0, 400.0, 0.0);
    for _ in 0..30 {
        list.wheel(Travel::Dips(-20.0), LINE, 1.0);
        list.step(FRAME);
    }
    assert_eq!(list.offset(), -30.0);
    assert_eq!(list.target(), 0.0);
    let back = |seconds| Back { stretch: 30.0, speed: 2380.0, time: seconds }.at();
    let (mean, worst) = error(&let_go, 45, back);
    assert!(mean < 0.5 && worst < 0.8, "{mean} and {worst} px off");

    // A flick that reached the end by itself.
    let flick = [
        (201.0, 3.0), (217.8, 9.0), (234.4, 13.0), (251.0, 14.0), (268.2, 15.0), (317.8, 14.0), (334.3, 13.0),
        (350.7, 11.0), (367.6, 10.0), (384.3, 9.0), (400.8, 8.0), (418.2, 7.0), (434.4, 6.0), (450.8, 5.0),
        (484.3, 4.0), (500.9, 3.0), (551.0, 2.0), (601.0, 1.0), (700.9, 0.0),
    ];
    let back = |seconds| Back { stretch: 0.0, speed: 1640.0, time: seconds }.at();
    let (mean, worst) = error(&flick, 15, back);
    assert!(mean < 0.6 && worst < 1.2, "{mean} and {worst} px off");
}

#[test]
fn fingers_that_let_go_past_an_end_leave_it_where_it_was() {
    let mut list = scroller(1000.0, 400.0, 590.0);
    for _ in 0..12 {
        list.wheel(Travel::Dips(25.5), LINE, 1.0);
        list.step(FRAME);
    }
    assert!((list.offset() - 614.8).abs() < 0.5, "{}", list.offset());
    // Turning back first lets go of what was pulled.
    list.wheel(Travel::Dips(-20.0), LINE, 1.0);
    list.step(FRAME);
    assert!(list.offset() > 600.0 && list.offset() < 614.0);
    let mut before = list.offset();
    while list.is_scrolling() {
        list.step(FRAME);
        assert!(list.offset() <= before && list.offset() >= 600.0);
        before = list.offset();
    }
    assert_eq!(list.offset(), 600.0);
    settle(&mut list);
    assert!(!list.step(FRAME));
}

#[test]
fn coasting_into_an_end_goes_past_it_once() {
    let mut list = scroller(4000.0, 400.0, 300.0);
    let (mut stroke, mut furthest, mut returned) = (24.0f32, 0.0f32, false);
    while stroke > 0.3 {
        list.wheel(Travel::Dips(-stroke), LINE, 1.0);
        list.step(FRAME);
        furthest = furthest.min(list.offset());
        returned |= furthest < -3.0 && list.offset() == 0.0;
        assert!(!returned || list.offset() == 0.0, "past the end again: {}", list.offset());
        stroke *= 0.96;
    }
    assert!(returned && furthest > -30.0, "{furthest}");
}

#[test]
fn the_scrollbar_stays_and_goes_as_on_the_mac() {
    // Since the wheel turned, that was 67.9 ms into the film.
    let mac = [
        (566.0, 1.0), (583.0, 1.0), (599.0, 1.0), (616.0, 0.9718), (633.0, 0.9299), (649.0, 0.8683), (666.0, 0.7878),
        (683.0, 0.6907), (699.0, 0.5817), (716.0, 0.4672), (733.0, 0.3550), (749.0, 0.2521), (766.0, 0.1640),
        (783.0, 0.0941), (799.0, 0.0438), (816.0, 0.0128), (833.0, 0.0004), (849.0, 0.0),
    ];
    let mut list = scroller(1000.0, 400.0, 0.0);
    // There in a frame, as the Mac's wheel is.
    list.show_at(10.0);
    let alpha = |seconds: f32| {
        let (mut list, frames) = (list.clone(), (seconds / 0.001).round() as usize);
        (0..frames).for_each(|_| _ = list.step(0.001));
        list.scrollbar_alpha
    };
    let far = mac.iter().map(|&(at, seen)| (alpha((at - 62.0) / 1000.0) - seen).abs()).fold(0.0, f32::max);
    assert!(far < 0.03, "{far}");
}

#[test]
fn it_is_as_far_at_any_refresh_rate() {
    let mut page = scroller(20_000.0, 400.0, 8000.0);
    page.page_by(1.0, 1.0);
    let mut pulled = scroller(1000.0, 400.0, 0.0);
    pulled.back = Some(Back { stretch: -40.0, speed: 0.0, time: 0.0 });
    // This one goes by whole pixels.
    let mut turned = scroller(20_000.0, 400.0, 0.0);
    turned.wheel(Travel::Lines(9.0), LINE, 1.0);
    for (list, off) in [(page, 0.05), (pulled, 0.05), (turned, 1.05)] {
        for seconds in [0.05, 0.1, 0.15] {
            let [slow, usual, fast] = [60.0, 120.0, 240.0].map(|rate| after(list.clone(), seconds, 1.0 / rate));
            assert!((slow - usual).abs() < off && (fast - usual).abs() < off, "{slow} {usual} {fast}");
        }
    }
}

#[test]
fn at_rest_it_asks_for_nothing() {
    let mut list = scroller(2000.0, 400.0, 0.0);
    assert!(!list.step(FRAME));
    for moves in [
        (|list| _ = list.wheel(Travel::Lines(3.0), LINE, 1.0)) as fn(&mut SmoothScroller),
        |list| list.page_by(1.0, 1.0),
        |list| list.ensure_visible(1800.0, 1820.0, 400.0),
        |list| _ = list.wheel(Travel::Dips(-3000.0), LINE, 1.0),
        |list| list.show_bar(),
    ] {
        moves(&mut list);
        let frames = settle(&mut list);
        // What is left of a movement is the scrollbar: 0.77 s of it.
        assert!((92..=160).contains(&frames), "{frames}");
        assert!(!list.is_animating() && !list.step(FRAME));
        assert_eq!(list.scrollbar_alpha, 0.0);
        assert_eq!(list.offset(), list.target());
    }
}

#[test]
fn it_stays_within_content_that_gets_shorter() {
    let mut list = scroller(2000.0, 400.0, 0.0);
    list.scroll_to(1500.0);
    for _ in 0..6 {
        list.step(FRAME);
    }
    let before = list.offset();
    list.set_bounds(1200.0, 400.0);
    assert_eq!((list.offset(), list.target()), (before, 800.0));
    settle(&mut list);
    assert_eq!(list.offset(), 800.0);
    list.set_bounds(450.0, 400.0);
    assert_eq!((list.offset(), list.target()), (50.0, 50.0));
    list.set_bounds(300.0, 400.0);
    assert_eq!(list.offset(), 0.0);
}

#[test]
fn what_is_asked_for_twice_goes_twice_as_far() {
    let mut list = scroller(2000.0, 400.0, 0.0);
    list.scroll_by(54.0);
    list.step(FRAME);
    list.scroll_by(54.0);
    assert_eq!(list.target(), 108.0);
    list.scroll_by(-108.0);
    settle(&mut list);
    assert_eq!(list.offset(), 0.0);
    list.ensure_visible(500.0, 530.0, 400.0);
    assert_eq!((list.offset(), list.target()), (0.0, 130.0));
    // What the arrow keys choose is there in one frame.
    assert!(list.step(FRAME) && !list.is_moving());
    assert_eq!((list.offset(), list.scrollbar_alpha), (130.0, 1.0));
    list.ensure_visible(200.0, 230.0, 400.0);
    assert_eq!(list.target(), 130.0);
    list.ensure_visible(100.0, 130.0, 400.0);
    assert_eq!(list.target(), 100.0);
}

#[test]
fn less_motion_goes_there_in_one_frame() {
    let mut list = scroller(1000.0, 200.0, 0.0);
    list.scroll_to(300.0);
    list.step(FRAME);
    list.set_reduced_motion(true);
    // Not before the frame: what draws the content looks at what a step changes.
    assert!(list.offset() < 100.0);
    assert!(list.step(FRAME) && !list.is_moving());
    assert_eq!(list.offset(), 300.0);
    list.page_by(1.0, 1.0);
    assert_eq!((list.offset(), list.target()), (300.0, 490.0));
    list.step(FRAME);
    assert_eq!(list.offset(), 490.0);
    list.wheel(Travel::Dips(-2000.0), LINE, 1.0);
    list.step(FRAME);
    assert_eq!((list.offset(), list.target()), (0.0, 0.0));
}

#[test]
fn a_scrollbar_under_the_pointer_stays_and_costs_nothing() {
    let mut list = scroller(1000.0, 200.0, 0.0);
    list.hold_bar(true);
    // One frame, to show it wider.
    assert!(list.step(FRAME) && !list.is_animating() && !list.step(FRAME));
    assert_eq!(list.bar(), (1.0, true));
    list.wheel(Travel::Dips(-20.0), LINE, 1.0);
    settle(&mut list);
    assert_eq!((list.offset(), list.scrollbar_alpha), (0.0, 1.0));
    list.hold_bar(false);
    assert_eq!(settle(&mut list), 93);
    assert_eq!(list.scrollbar_alpha, 0.0);
}

/// The scrollbar goes under the pointer that holds it, whatever the scroller goes by.
#[test]
fn a_scrollbar_goes_with_the_pointer_that_holds_it() {
    // A window at 200%, and scrollers that go by its pixels and by DIPs.
    let view = RectF::new(100.0, 50.0, 600.0, 800.0);
    for unit in [1.0, 2.0] {
        let mut list = scroller(4000.0 / unit, 800.0 / unit, 0.0);
        let thumb = list.thumb(view, 2.0).unwrap();
        let (x, y) = (thumb.x + 2.0, thumb.y + 20.0);
        assert!(!list.bar_hover(view, (x - 60.0, y), 2.0) && !list.is_animating());

        // It shows under the pointer, wide from the next frame, and stays at no cost.
        assert!(list.bar_hover(view, (x, y), 2.0));
        assert!(list.step(FRAME));
        assert_eq!((list.bar(), list.is_animating()), ((1.0, true), false));

        assert!(list.bar_press(view, (x, y), 2.0) && list.bar_is_held());
        // Held, it follows the pointer outside the strip too, and to the pixel.
        for to in [y + 1.0, y + 150.0, y + 40.0] {
            assert!(list.bar_hover(view, (x - 300.0, to), 2.0));
            list.step(FRAME);
            let at = list.thumb(view, 2.0).unwrap();
            assert!((at.y - (to - 20.0)).abs() < 0.01, "{} and {to}", at.y);
            assert!(!list.is_animating(), "it is there");
        }
        list.bar_hover(view, (x, 5_000.0), 2.0);
        list.step(FRAME);
        assert_eq!(list.offset(), list.max_offset);

        // Let go outside, it goes away as it does after a wheel.
        let away = (x - 300.0, y);
        assert!(list.bar_let_go(view, away, 2.0) && !list.bar_let_go(view, away, 2.0));
        assert!(settle(&mut list) > 60);
        assert_eq!((list.bar(), list.offset()), ((0.0, false), list.max_offset));
    }
}

#[test]
fn a_press_beside_the_thumb_turns_a_page_towards_it() {
    let view = RectF::new(0.0, 0.0, 300.0, 400.0);
    for unit in [1.0, 2.0] {
        let mut list = scroller(4000.0 / unit, 400.0 / unit, 0.0);
        assert!(list.bar_press(view, (295.0, 300.0), 1.0) && !list.bar_is_held());
        settle(&mut list);
        assert!((list.offset() * unit - 390.0).abs() < 0.01, "{}", list.offset());
        assert!(list.bar_press(view, (295.0, 1.0), 1.0));
        settle(&mut list);
        assert_eq!(list.offset(), 0.0);
    }
}

#[test]
fn what_is_dragged_over_a_scrollbar_does_not_take_it() {
    let view = RectF::new(0.0, 0.0, 300.0, 400.0);
    let mut list = scroller(4000.0, 400.0, 0.0);
    assert!(!list.bar_press(view, (100.0, 10.0), 1.0));
    assert!(!list.bar_hover(view, (295.0, 10.0), 1.0) && !list.is_animating());
    assert!(!list.bar_release());
    assert!(list.bar_hover(view, (295.0, 10.0), 1.0));
    list.bar_leave();
    settle(&mut list);
    assert_eq!(list.bar(), (0.0, false));

    // What fits has no scrollbar to be on.
    let mut short = scroller(400.0, 400.0, 0.0);
    assert!(!short.bar_hover(view, (295.0, 10.0), 1.0) && !short.bar_press(view, (295.0, 10.0), 1.0));
}
