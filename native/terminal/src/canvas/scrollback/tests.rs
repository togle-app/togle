//! A phone in someone's hand and a host with made-up lines.
use super::*;
use crate::{Cell, Rgb};
use egui::{
    CentralPanel, Context, Event, PointerButton, Pos2, RawInput, TouchDeviceId, TouchId,
    TouchPhase, Vec2,
};
use std::collections::BTreeMap;

const TICK: f64 = 1. / 60.;
const COLUMNS: usize = 100;

impl Scrollback {
    fn live(&mut self, frame: Frame, place: Option<ScreenPlace>) {
        self.receive_marked(frame, place, TerminalMarks::default(), None);
    }

    fn add(&mut self, frame: Frame, place: ScreenPlace) {
        self.add_marked(frame, place, TerminalMarks::default());
    }

    fn finds_words(&self) -> bool {
        self.search.is_some()
    }
}

/// A terminal whose program prints numbered lines. Some of them are wider
/// than the phone.
struct Host {
    rows: usize,
    printed: u64,
    /// How many lines above the live screen it remembers.
    keeps: u64,
    wheel: Wheel,
    /// A row that a program keeps below its output.
    foot: Option<&'static str>,
}

fn line(number: u64) -> String {
    let more = if number.is_multiple_of(5) {
        "and some words that do not fit the width of a phone at all"
    } else {
        ""
    };
    format!("{number} {more}").trim_end().to_owned()
}

fn row(words: &str) -> Vec<Cell> {
    let cell = |letter: char| Cell {
        style: Default::default(),
        text: letter.into(),
        foreground: Rgb(200, 200, 200),
        background: Rgb(0, 0, 0),
        selected: false,
    };
    format!("{words:<COLUMNS$}").chars().map(cell).collect()
}

fn frame(rows: Vec<Vec<Cell>>) -> Frame {
    Frame {
        cursor: Some((0, rows.len() as u16 - 1)),
        background: Rgb(0, 0, 0),
        rows,
    }
}

#[test]
fn editing_wrapping_and_erasing_match_a_clean_layout_even_after_rotation() {
    use crate::ahead::Edit;
    let mut original = frame(vec![row("top"), row(""), row("$ "), row(""), row("")]);
    original.cursor = Some((2, 2));
    let mut phone = Scrollback::default();
    phone.live(original.clone(), Some(ScreenPlace::default()));
    let words = [
        "x",
        "edit two words",
        "a very long line of text",
        "a",
        "",
        "  ",
    ];
    for columns in [13, 24, 8, 39] {
        phone.page.fit(Room {
            columns,
            row: 16.,
            height: 1024.,
        });
        for y in [2, 4, 1, 0, 3] {
            for (index, text) in words.into_iter().enumerate() {
                let mut edited = original.clone();
                edited.rows[y] = row(text);
                edited.cursor = (index != 4).then_some((text.len() as u16, y as u16));
                if index == 2 {
                    edited.rows[y][0].text = "雪".into();
                    edited.rows[y][1].text.clear();
                    edited.rows[y][2].text = "e\u{301}".into();
                    edited.rows[y][2].style.flags = togle_session::CellStyle::UNDERLINE;
                }
                phone.preview(Some(Edit {
                    rows: &[(y, edited.rows[y].clone())],
                    cursor: edited.cursor,
                }));
                let actual = phone.page.look().0;
                let expected = Reflow::fit(&edited, columns);
                assert_eq!(
                    actual.cursor, expected.frame.cursor,
                    "{columns}, {y}, {index}"
                );
                assert_eq!(actual.rows.len(), expected.frame.rows.len());
                for (line, reference) in actual.rows.iter().zip(&expected.frame.rows) {
                    assert_eq!(line.len(), reference.len());
                    for (a, b) in line.iter().zip(reference) {
                        assert_eq!((&a.text, a.style), (&b.text, b.style));
                    }
                }
            }
        }
        phone.preview(None);
        assert_eq!(phone.page.look().0.cursor, original.cursor);
    }
}

#[test]
fn a_local_edit_can_change_several_rows() {
    use crate::ahead::Edit;
    let source = |rows: [&str; 4], cursor| {
        let mut frame = frame(rows.map(row).to_vec());
        frame.cursor = Some(cursor);
        frame
    };
    let real = source(["first", "", "the message", "foot"], (11, 2));
    let grown = source(["first", "the message", "that goes on", "foot"], (12, 2));
    let mut phone = Scrollback::default();
    phone.live(real.clone(), Some(ScreenPlace::default()));
    for columns in [40, 8] {
        phone.page.fit(Room {
            columns,
            row: 16.,
            height: 320.,
        });
        let shows = |phone: &mut Scrollback, frame: &Frame| {
            let fitted = Reflow::fit(frame, columns);
            let shown = phone.page.look().0;
            assert_eq!(
                serde_json::to_value(shown).unwrap(),
                serde_json::to_value(fitted.frame).unwrap()
            );
        };
        let rows = |from: usize, frame: &Frame| {
            let rows = (from..3).map(|y| (y, frame.rows[y].clone()));
            rows.collect::<Vec<_>>()
        };
        // More rows, then one, then only another cursor, and none.
        for (from, edited) in [
            (1, &grown),
            (2, &source(["first", "", "the", "foot"], (3, 2))),
        ] {
            phone.preview(Some(Edit {
                rows: &rows(from, edited),
                cursor: edited.cursor,
            }));
            shows(&mut phone, edited);
        }
        let moved = source(["first", "", "the message", "foot"], (4, 2));
        phone.preview(Some(Edit {
            rows: &[],
            cursor: moved.cursor,
        }));
        shows(&mut phone, &moved);
        phone.preview(None);
        shows(&mut phone, &real);
    }
}

#[test]
fn a_local_edit_reflows_only_its_own_row_and_never_enters_history() {
    use crate::ahead::Edit;
    let mut phone = Scrollback::default();
    let source = || frame(vec![row("first"), row("$ "), row("foot")]);
    let mut original = source();
    original.cursor = Some((2, 1));
    let place = ScreenPlace::default();
    phone.live(original.clone(), Some(place));
    let room = Room {
        columns: 12,
        row: 16.,
        height: 320.,
    };
    phone.page.fit(room);
    let before = phone.page.look().0.rows[0].as_ptr();
    for words in ["$ a", "$ ab", "$ a very long line over two wraps", "$ abc"] {
        let cells = row(words);
        let cursor = Some((words.len() as u16, 1));
        phone.preview(Some(Edit {
            rows: &[(1, cells.clone())],
            cursor,
        }));
        let mut expected = source();
        expected.rows[1] = cells;
        expected.cursor = cursor;
        let fitted = Reflow::fit(&expected, room.columns);
        let shown = phone.page.look().0;
        assert_eq!(
            serde_json::to_value(shown).unwrap(),
            serde_json::to_value(fitted.frame).unwrap()
        );
        if words == "$ a" {
            assert_eq!(before, shown.rows[0].as_ptr(), "untouched rows are reused");
        }
        assert_eq!(phone.received().unwrap().cursor, original.cursor);
        assert_eq!(phone.received().unwrap().rows[1][2].text, " ");
    }
    phone.page.fit(Room {
        columns: 15,
        ..room
    });
    assert_eq!(phone.page.look().0.rows[1][2].text, "a");
    phone.preview(None);
    assert_eq!(phone.page.look().0.rows[1][2].text, " ");
    let cells = row("$ pending");
    phone.preview(Some(Edit {
        rows: &[(1, cells)],
        cursor: Some((9, 1)),
    }));
    phone.live(
        source(),
        Some(ScreenPlace {
            scrolled: 2,
            kept: 2,
            ..place
        }),
    );
    let stored = phone.page.lines().cells(1).unwrap();
    assert!(stored.iter().all(|cell| cell.text != "p"));
}

impl Host {
    fn new(printed: u64) -> Self {
        Self {
            rows: 32,
            printed,
            keeps: 5_000,
            wheel: Wheel::History,
            foot: None,
        }
    }

    fn place(&self, back: u32) -> ScreenPlace {
        let rows = self.rows - usize::from(self.foot.is_some());
        let scrolled = self.printed.saturating_sub(rows as u64);
        let kept = scrolled.min(self.keeps);
        ScreenPlace {
            scrolled,
            kept,
            back: back.min(kept as u32),
            wheel: self.wheel,
            mouse: None,
            cursor: Default::default(),
            drawing: None,
            fills: false,
        }
    }

    fn screen(&self, back: u32) -> (Frame, ScreenPlace) {
        let place = self.place(back);
        let first = place.scrolled - u64::from(place.back);
        let mut rows: Vec<_> = (first..self.printed)
            .take(self.rows)
            .map(|number| row(&line(number)))
            .collect();
        if let Some(foot) = self.foot.filter(|_| rows.len() < self.rows) {
            rows.push(row(foot));
        }
        rows.resize(self.rows, row(""));
        (frame(rows), place)
    }
}

#[test]
fn unanswered_history_does_not_retry_on_every_swipe_frame() {
    let mut phone = Scrollback::default();
    let (live, place) = Host::new(100).screen(0);
    phone.live(live, Some(place));
    phone.page.fit(Room {
        columns: COLUMNS,
        row: 16.,
        height: 512.,
    });
    assert!(phone.loading.next(&phone.page, 0.).is_none());
    phone.page.swipe(-16., false);
    phone.page.look();
    let requested = phone.loading.next(&phone.page, 2.).unwrap();
    phone.unanswered();
    for tick in 1..60 {
        assert!(
            phone
                .loading
                .next(&phone.page, 2. + f64::from(tick) * TICK)
                .is_none()
        );
    }
    assert_eq!(phone.loading.next(&phone.page, 3.1), Some(requested));
}

#[test]
fn swiping_moves_overlapping_history_and_live_rows_but_new_output_replaces_them() {
    let host = Host {
        rows: 4,
        ..Host::new(8)
    };
    let mut phone = Scrollback::default();
    let (live, place) = host.screen(0);
    phone.live(live, Some(place));
    let (history, older) = host.screen(4);
    phone.add(history, older);
    phone.page.fit(Room {
        columns: COLUMNS,
        row: 16.,
        height: 48.,
    });
    let first = phone.page.look().0.rows[0].as_ptr();
    phone.page.swipe(-16., false);
    let view = phone.page.look().0;
    assert_eq!(view.rows[1].as_ptr(), first);
    assert_eq!(view.cursor, Some((0, 3)));

    phone.page.swipe(-16., false);
    let view = phone.page.look().0;
    assert_eq!(view.rows[2].as_ptr(), first);
    assert_eq!(view.cursor, None);
    let history = view.rows[0].as_ptr();
    phone.page.swipe(-16., false);
    let view = phone.page.look().0;
    assert_eq!(view.rows[1].as_ptr(), history);
    assert_eq!(view.rows[3].as_ptr(), first);
    phone.page.swipe(32., false);
    let view = phone.page.look().0;
    assert_eq!(view.rows[1].as_ptr(), first);
    assert_eq!(view.cursor, Some((0, 3)));

    let (mut live, place) = host.screen(0);
    live.rows[1] = row("changed");
    phone.live(live, Some(place));
    phone.page.swipe(-16., false);
    let view = phone.page.look().0;
    assert_eq!(view.rows[2][0].text, "c");
}

struct Phone {
    ctx: Context,
    time: f64,
    height: f32,
    screen: Scrollback,
    viewer: Viewer,
    /// How long an answer of the host takes, and the one on its way.
    delay: f64,
    asked: Option<(f64, Load)>,
    /// How often each line came.
    came: BTreeMap<u64, u32>,
    asks: usize,
    seen: Viewed,
}

const MIDDLE: Pos2 = pos2(200., 300.);

impl Phone {
    fn new() -> Self {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        Self {
            ctx,
            time: 0.,
            height: 570.,
            screen: Scrollback::default(),
            viewer: Viewer {
                types: true,
                clicks: false,
                free: true,
                loads: true,
                away: false,
            },
            delay: 0.1,
            asked: None,
            came: BTreeMap::new(),
            asks: 0,
            seen: Viewed::default(),
        }
    }

    fn with(host: &Host) -> Self {
        let mut phone = Self::new();
        phone.live(host);
        phone.frame(Vec::new());
        phone
    }

    fn live(&mut self, host: &Host) {
        let (frame, place) = host.screen(0);
        self.screen.live(frame, Some(place));
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += TICK;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(390., 800.))),
            time: Some(self.time),
            events,
            focused: true,
            ..Default::default()
        };
        let (screen, viewer, height) = (&mut self.screen, self.viewer, self.height);
        let mut viewed = Viewed::default();
        let _ = self.ctx.run(input, |ctx| {
            let page = CentralPanel::default().frame(egui::Frame::NONE);
            page.show(ctx, |ui| {
                screen.search_line(ui);
                viewed = screen.show(ui, height, viewer);
            });
        });
        if let Some(load) = viewed.load {
            assert!(self.asked.is_none(), "one answer after another");
            self.asked = Some((self.time + self.delay, load));
            self.asks += 1;
        }
        self.seen.tapped |= viewed.tapped;
        self.seen.link = viewed.link.or(self.seen.link.take());
        self.seen.click = viewed.click.or(self.seen.click.take());
        self.seen.held = viewed.held.or(self.seen.held);
        self.seen.latest |= viewed.latest;
        self.seen.resized |= viewed.resized;
        self.seen.turn = viewed.turn.or(self.seen.turn);
        if let Some(keys) = viewed.keys {
            self.seen.keys.get_or_insert_default().push_str(&keys);
        }
    }

    fn cell(&self) -> Vec2 {
        let mut cell = Vec2::ZERO;
        let _ = self.ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                cell = Letters::of(ui, Density::Touch).cell(ui);
            });
        });
        cell
    }

    /// Someone looks for these words and waits for the host.
    fn search(&mut self, host: &Host, words: &str) {
        self.screen.look_for_words();
        self.frame(Vec::new());
        self.frame(vec![Event::Text(words.into())]);
        self.wait(host, 3.);
    }

    fn enter(&mut self, host: &Host) {
        let key = |pressed| Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![key(true), key(false)]);
        self.wait(host, 3.);
    }

    /// Whether a row in view begins with these words.
    fn shows(&mut self, words: &str) -> bool {
        let tall = self.height;
        let mut rows = self.rows().into_iter();
        rows.any(|(row, top)| row.starts_with(words) && (0. ..tall).contains(&top))
    }

    /// What happened since the last time.
    fn seen(&mut self) -> Viewed {
        std::mem::take(&mut self.seen)
    }

    /// Lets the host answer.
    fn answer(&mut self, host: &Host) {
        if let Some((at, load)) = self.asked.take_if(|(at, _)| *at <= self.time) {
            let (frame, place) = host.screen(load.rows);
            let first = place.scrolled - u64::from(place.back);
            for number in first..(first + host.rows as u64).min(place.scrolled) {
                *self.came.entry(number).or_default() += 1;
            }
            assert!(at > 0.);
            self.screen.add(frame, place);
        }
    }

    fn wait(&mut self, host: &Host, seconds: f64) {
        let end = self.time + seconds;
        while self.time < end {
            self.frame(Vec::new());
            self.answer(host);
        }
    }

    fn press(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at), button(at, true)]);
    }

    fn lift(&mut self, at: Pos2) {
        self.frame(vec![button(at, false), Event::PointerGone]);
    }

    fn tap(&mut self, at: Pos2) {
        self.press(at);
        self.lift(at);
    }

    /// A finger that goes down by so many points, at 1500 points per second,
    /// and lifts at that speed.
    fn swipe(&mut self, host: &Host, down: f32) {
        let step = 25_f32.copysign(down);
        let mut at = MIDDLE - vec2(0., down / 2.);
        self.press(at);
        for _ in 0..(down / step) as usize {
            at.y += step;
            self.frame(vec![Event::PointerMoved(at)]);
            self.answer(host);
        }
        self.lift(at);
    }

    /// The words of each row in view and how far its top is from the edge.
    fn rows(&mut self) -> Vec<(String, f32)> {
        let row = self.screen.page.row_height();
        let (frame, hidden) = self.screen.page.look();
        let rows = frame.rows.iter().enumerate().map(|(index, cells)| {
            let words: String = cells.iter().map(|cell| cell.text.as_str()).collect();
            (words.trim_end().to_owned(), index as f32 * row - hidden)
        });
        rows.collect()
    }

    /// Where the row with these words is.
    fn finds(&mut self, words: &str) -> Option<f32> {
        let rows = self.rows();
        let row = rows.iter().find(|(row, _)| row == words);
        row.map(|(_, at)| *at)
    }

    /// The numbers of the lines in view. Every line must be there once.
    fn numbers(&mut self) -> Vec<u64> {
        let rows = self.rows();
        let mut numbers = Vec::new();
        for (words, _) in &rows {
            let first = words.split(' ').next().unwrap_or_default();
            if let Ok(number) = first.parse::<u64>() {
                numbers.push(number);
            }
        }
        assert!(
            numbers.windows(2).all(|pair| pair[0] + 1 == pair[1]),
            "{rows:?}"
        );
        numbers
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
    Event::Touch {
        device_id: TouchDeviceId(1),
        id: TouchId(id),
        phase,
        pos,
        force: None,
    }
}

#[test]
fn the_text_stays_under_the_finger_and_goes_on_when_it_lifts() {
    let host = Host::new(400);
    let mut phone = Phone::with(&host);
    phone.wait(&host, 3.);
    assert_eq!(phone.numbers().last(), Some(&399), "it opens at the end");
    let rows = phone.rows();
    let whole = |(words, at): &&(String, f32)| *at > 0. && words.parse::<u64>().is_ok();
    let (words, start) = rows.iter().find(whole).unwrap().clone();

    phone.press(MIDDLE);
    phone.frame(vec![Event::PointerMoved(MIDDLE + vec2(1., 5.))]);
    assert_eq!(phone.finds(&words), Some(start), "this can be a tap");
    phone.frame(vec![Event::PointerMoved(MIDDLE + vec2(0., 20.))]);
    let moved = phone.finds(&words).unwrap() - start;
    assert!((14. ..=20.).contains(&moved), "{moved}");
    for step in 2..6 {
        let finger = 20. * step as f32;
        phone.frame(vec![Event::PointerMoved(MIDDLE + vec2(0., finger))]);
        let now = phone.finds(&words).unwrap() - start;
        assert!((now - moved - (finger - 20.)).abs() < 0.01, "{now}");
    }
    let before = phone.finds(&words).unwrap();
    phone.lift(MIDDLE + vec2(0., 100.));
    assert!(!phone.seen().tapped);
    // It slows down and stops without a jump.
    let mut steps = Vec::new();
    let mut last = before;
    while !phone.screen.is_still() {
        phone.wait(&host, TICK);
        let Some(now) = phone.finds(&words) else {
            break;
        };
        steps.push(now - last);
        last = now;
    }
    assert!(steps.len() > 20 && steps[1] > 10., "{steps:?}");
    assert!(steps[1..].windows(2).all(|pair| pair[1] <= pair[0] + 0.01));
    phone.wait(&host, 3.);
    assert!(phone.screen.is_still());
    let stopped = phone.rows();
    phone.wait(&host, 1.);
    assert_eq!(phone.rows(), stopped);
}

#[test]
fn a_finger_that_stops_the_page_does_not_open_the_keyboard() {
    let host = Host::new(2_000);
    let mut phone = Phone::with(&host);
    phone.wait(&host, 3.);
    phone.swipe(&host, 200.);
    phone.wait(&host, 0.1);
    assert!(!phone.screen.is_still());
    phone.tap(MIDDLE);
    assert!(phone.screen.is_still() && !phone.seen().tapped);
    let rows = phone.rows();
    phone.wait(&host, 0.5);
    assert_eq!(phone.rows(), rows);
    phone.tap(MIDDLE);
    assert!(phone.seen().tapped);
    assert_eq!(phone.rows(), rows, "a tap moves nothing");

    // Quick swipes one after another go faster.
    let far = |phone: &mut Phone, swipes: usize| {
        for _ in 0..swipes {
            phone.wait(&host, 0.1);
            phone.swipe(&host, 200.);
        }
        let from = phone.numbers()[0];
        phone.wait(&host, 4.);
        from - phone.numbers()[0]
    };
    let (one, three) = (far(&mut phone, 1), far(&mut phone, 3));
    assert!(one > 20 && three > one * 5 / 4, "{one} {three}");
}

#[test]
fn new_output_does_not_move_someone_who_reads_further_up() {
    let mut host = Host::new(900);
    let mut phone = Phone::with(&host);
    phone.wait(&host, 3.);
    phone.swipe(&host, 300.);
    phone.wait(&host, 4.);
    let rows = phone.rows();
    assert!(phone.numbers()[0] < 880);
    for lines in [1, 3, 40, 7, 200] {
        host.printed += lines;
        phone.live(&host);
        phone.wait(&host, 0.3);
        assert_eq!(phone.rows(), rows, "after {lines} more");
    }
    phone.wait(&host, 3.);
    assert_eq!(phone.rows(), rows);

    // The button leads to the end, and the page stays there.
    phone.tap(pos2(195., 570. - 12. - 24.));
    assert!(phone.seen().latest);
    assert_eq!(phone.numbers().last(), Some(&(host.printed - 1)));
    host.printed += 9;
    phone.live(&host);
    phone.wait(&host, 0.1);
    assert_eq!(phone.numbers().last(), Some(&(host.printed - 1)));
    phone.tap(pos2(195., 570. - 12. - 24.));
    assert!(!phone.seen().latest, "the button is gone at the end");
}

#[test]
fn a_small_terminal_on_a_high_phone_keeps_the_place_too() {
    let mut host = Host::new(0);
    host.rows = 24;
    let mut phone = Phone::new();
    phone.height = 676.;
    for lines in [6, 340, 539] {
        host.printed += lines;
        phone.live(&host);
        phone.wait(&host, 0.2);
    }
    // The program works on without a word while someone reads.
    phone.swipe(&host, 340.);
    phone.wait(&host, 60.);
    let rows = phone.rows();
    assert!(phone.numbers()[0] < 840);
    host.printed += 61;
    phone.live(&host);
    phone.wait(&host, 5.);
    assert_eq!(phone.rows(), rows);
}

#[test]
fn someone_who_reads_the_live_screen_keeps_the_place_when_it_scrolls_out() {
    let mut host = Host::new(300);
    host.foot = Some("> a draft");
    let mut phone = Phone::with(&host);
    phone.viewer.loads = false;
    // The live screen is higher than the view. This is still a part of it.
    phone.press(MIDDLE);
    phone.frame(vec![Event::PointerMoved(MIDDLE + vec2(0., 12.))]);
    phone.wait(&host, 0.3);
    phone.lift(MIDDLE + vec2(0., 12.));
    assert!(!phone.screen.page.at_end());
    let words = line(291);
    let place = phone.finds(&words).unwrap();
    host.printed += 40;
    phone.live(&host);
    phone.wait(&host, 0.1);
    assert_eq!(phone.finds(&words), Some(place));
    let rows = phone.rows();
    // What the live screen said there last was the draft. The host knows
    // what came in its place.
    assert!(
        rows.iter().any(|(words, _)| words == "> a draft"),
        "{rows:?}"
    );
    phone.viewer.loads = true;
    phone.wait(&host, 3.);
    assert_eq!(phone.finds(&words), Some(place));
    phone.numbers();
    let rows = phone.rows();
    assert!(
        !rows.iter().any(|(words, _)| words == "> a draft"),
        "{rows:?}"
    );
}

#[test]
fn earlier_lines_come_once_and_before_the_reader() {
    let host = Host::new(1_200);
    let mut phone = Phone::with(&host);
    phone.wait(&host, 1.);
    assert_eq!(phone.asks, 0, "nobody needs them yet");
    phone.wait(&host, 2.);
    assert_eq!(phone.asks, 3);
    phone.wait(&host, 5.);
    assert_eq!(phone.asks, 3, "these are enough at the end");

    // Up to the very first line. The reader never sees a gap at this speed.
    let mut swipes = 0;
    while phone.numbers().first() != Some(&0) {
        phone.swipe(&host, 300.);
        for _ in 0..90 {
            phone.wait(&host, TICK);
            let rows = phone.rows();
            assert!(rows.iter().all(|(words, _)| !words.is_empty()), "{rows:?}");
        }
        swipes += 1;
        assert!(swipes < 60);
    }
    let (first, top) = phone.rows()[0].clone();
    assert!(
        first.starts_with("0 and some words") && top == 0.,
        "{first}"
    );
    phone.wait(&host, 3.);
    let place = host.place(0);
    assert_eq!(phone.came.len() as u64, place.scrolled, "all of them");
    let twice = phone.came.values().filter(|times| **times > 1).count();
    assert!(twice <= host.rows, "{twice} lines came twice");

    // And back down. The lines are still here.
    let asks = phone.asks;
    while !phone.screen.page.at_end() {
        phone.swipe(&host, -300.);
        phone.wait(&host, 1.5);
        phone.numbers();
    }
    assert_eq!(phone.asks, asks);
    assert_eq!(phone.numbers().last(), Some(&1_199));
}

#[test]
fn a_program_that_prints_all_the_time_does_not_outrun_the_reader() {
    let mut host = Host::new(3_000);
    let mut phone = Phone::with(&host);
    phone.delay = 0.3;
    for _ in 0..6 {
        phone.swipe(&host, 300.);
        for _ in 0..30 {
            // Two lines with each picture, 36 until an answer is here.
            host.printed += 2;
            phone.live(&host);
            phone.wait(&host, TICK);
        }
    }
    for _ in 0..240 {
        host.printed += 2;
        phone.live(&host);
        phone.wait(&host, TICK);
    }
    let rows = phone.rows();
    assert!(rows.iter().all(|(words, _)| !words.is_empty()), "{rows:?}");
    assert!(*phone.numbers().last().unwrap() < 2_990);
}

#[test]
fn lines_that_the_host_forgets_stay_as_long_as_someone_reads_them() {
    let mut host = Host::new(1_000);
    host.keeps = 300;
    let mut phone = Phone::with(&host);
    phone.wait(&host, 3.);
    let oldest = host.place(0).scrolled - 300;
    while phone.numbers().first() != Some(&oldest) {
        phone.swipe(&host, 400.);
        phone.wait(&host, 3.);
    }
    let rows = phone.rows();
    // It drops many at once.
    host.keeps = 120;
    host.printed += 60;
    phone.live(&host);
    phone.wait(&host, 2.);
    assert_eq!(phone.rows(), rows);
    // Back at the end they are gone, and the page begins further down.
    phone.screen.to_latest();
    phone.live(&host);
    let oldest = host.place(0).scrolled - 120;
    for _ in 0..12 {
        phone.swipe(&host, 400.);
        phone.wait(&host, 2.);
    }
    assert_eq!(phone.numbers().first(), Some(&oldest));
}

#[test]
fn cleared_lines_and_another_width_lead_to_the_end() {
    let mut host = Host::new(600);
    let mut phone = Phone::with(&host);
    phone.wait(&host, 3.);
    phone.swipe(&host, 300.);
    phone.wait(&host, 3.);
    assert!(!phone.screen.page.at_end());
    // The host counts on after `clear`.
    let mut place = host.place(0);
    (place.scrolled, place.kept) = (place.scrolled + 40, 0);
    let mut rows = vec![row("$")];
    rows.resize(host.rows, row(""));
    phone.screen.live(frame(rows), Some(place));
    phone.wait(&host, 0.1);
    assert_eq!(phone.rows()[0].0, "$");
    assert_eq!(phone.screen.page.lines().len(), 0);

    // A new width gives all lines new numbers.
    phone.live(&host);
    phone.wait(&host, 3.);
    phone.swipe(&host, 300.);
    phone.wait(&host, 3.);
    let (mut narrow, place) = host.screen(0);
    for row in &mut narrow.rows {
        row.truncate(60);
    }
    host.printed += 1;
    phone.screen.live(narrow, Some(place));
    phone.viewer.loads = false;
    phone.wait(&host, 0.1);
    assert!(phone.screen.page.at_end());
    assert_eq!(phone.screen.page.lines().len(), 0);
}

#[test]
fn larger_letters_keep_the_first_words_in_view() {
    let host = Host::new(800);
    let mut phone = Phone::with(&host);
    phone.wait(&host, 3.);
    phone.swipe(&host, 300.);
    phone.wait(&host, 3.);
    let first = phone.numbers()[0];
    let columns = phone.screen.page.columns();
    // Two fingers go apart to twice the distance.
    let (left, right) = (pos2(150., 300.), pos2(250., 300.));
    phone.frame(vec![
        touch(1, TouchPhase::Start, left),
        Event::PointerMoved(left),
        button(left, true),
        touch(2, TouchPhase::Start, right),
    ]);
    for step in 1..=10 {
        let by = vec2(5. * step as f32, 0.);
        phone.frame(vec![
            touch(1, TouchPhase::Move, left - by),
            Event::PointerMoved(left - by),
            touch(2, TouchPhase::Move, right + by),
        ]);
        phone.answer(&host);
    }
    assert!(!phone.seen().resized, "the fingers are still there");
    let last = left - vec2(50., 0.);
    phone.frame(vec![touch(2, TouchPhase::End, right + vec2(50., 0.))]);
    // The finger that stays moves nothing.
    phone.frame(vec![
        touch(1, TouchPhase::Move, last + vec2(0., 80.)),
        Event::PointerMoved(last + vec2(0., 80.)),
    ]);
    phone.frame(vec![
        touch(1, TouchPhase::End, last),
        button(last, false),
        Event::PointerGone,
    ]);
    phone.wait(&host, 0.2);
    let seen = phone.seen();
    assert!(seen.resized && !seen.tapped);
    let size = TerminalLook::of(&phone.ctx).size(Density::Touch);
    assert_eq!(size, *SIZES.end());
    assert!(phone.screen.page.columns() < columns);
    assert!(phone.numbers()[0].abs_diff(first) <= 1);
}

#[test]
fn holding_a_word_selects_it_without_typing_or_turning_the_wheel() {
    let host = Host::new(625);
    let mut phone = Phone::with(&host);
    let cell = phone.cell();
    phone.frame(Vec::new());
    let y = phone.finds("623").unwrap();
    let at = pos2(1.5 * cell.x, y + cell.y * 0.5);
    phone.press(at);
    phone.wait(&host, 0.3);
    assert!(phone.seen().held.is_none());
    phone.wait(&host, 0.2);
    let pressed = phone.seen().held.expect("word under the finger");
    phone.lift(at);
    let seen = phone.seen();
    assert!(!seen.tapped && seen.click.is_none() && seen.keys.is_none() && seen.held.is_none());
    let mut frozen = None;
    let _ = phone.ctx.run(RawInput::default(), |ctx| {
        CentralPanel::default().show(ctx, |ui| frozen = phone.screen.freeze(ui));
    });
    let mut frozen = frozen.unwrap();
    let selected = frozen.word(pressed).unwrap();
    assert_eq!(frozen.text(&selected), "623");
    phone.live(&Host::new(690));
    assert_eq!(frozen.text(&selected), "623");
}

#[test]
fn links_follow_host_wraps_and_phone_reflow_into_scrollback() {
    let mut phone = Scrollback::default();
    let first = "x".repeat(COLUMNS - 15) + " https://a.test";
    let live = || frame(vec![row("Docs"), row(&first), row("/page).")]);
    let marks = TerminalMarks {
        links: vec![togle_session::TerminalLink {
            row: 0,
            from: 0,
            to: 4,
            url: "https://b.test/docs".into(),
        }],
        wrapped: vec![1],
    };
    let place = ScreenPlace::default();
    phone.receive_marked(live(), Some(place), marks.clone(), None);
    let room = Room {
        columns: 20,
        row: 16.,
        height: 320.,
    };
    phone.page.fit(room);
    let check = |phone: &mut Scrollback| {
        phone.page.look();
        let at = |x, y| phone.page.link_at(x, y).map(|link| link.url.to_string());
        assert_eq!(at(2, 0).as_deref(), Some("https://b.test/docs"));
        assert_eq!(at(4, 0), None);
        assert_eq!(at(18, 5).as_deref(), Some("https://a.test/page"));
        assert_eq!(at(1, 6).as_deref(), Some("https://a.test/page"));
        assert_eq!(at(5, 6), None);
    };
    check(&mut phone);
    phone.preview(Some(crate::ahead::Edit {
        rows: &[(0, row("Edit"))],
        cursor: Some((4, 0)),
    }));
    phone.page.look();
    assert!(phone.page.link_at(2, 0).is_none());
    // Two lines scroll out. The URL now crosses from history to live.
    let place = ScreenPlace {
        scrolled: 2,
        kept: 2,
        ..place
    };
    phone.live(frame(vec![row("/page)."), row("new")]), Some(place));
    phone.page.swipe(-1000., false);
    check(&mut phone);
    phone.add_marked(live(), ScreenPlace { back: 2, ..place }, marks);
    check(&mut phone);
}

#[test]
fn a_phone_never_opens_the_prefix_of_a_link_cut_off_by_the_host_viewport() {
    let mut phone = Scrollback::default();
    let first = "x".repeat(COLUMNS - 15) + " https://a.test";
    let marks = TerminalMarks {
        wrapped: vec![0],
        ..Default::default()
    };
    phone.receive_marked(frame(vec![row(&first)]), None, marks.clone(), None);
    phone.page.fit(Room {
        columns: 20,
        row: 16.,
        height: 320.,
    });
    phone.page.look();
    assert!(phone.page.link_at(18, 4).is_none());
    phone.receive_marked(frame(vec![row(&first), row("/docs")]), None, marks, None);
    phone.page.look();
    for (x, y) in [(18, 4), (1, 5)] {
        let link = phone.page.link_at(x, y).unwrap();
        assert_eq!(link.url.as_str(), "https://a.test/docs");
    }
}

#[test]
fn only_a_stationary_tap_on_the_same_address_opens_a_link() {
    let mut phone = Phone::new();
    phone.viewer.clicks = true;
    let place = ScreenPlace {
        wheel: Wheel::Mouse,
        mouse: Some(Wheel::Mouse),
        ..Default::default()
    };
    let show = |phone: &mut Phone, url: &str| {
        let marks = TerminalMarks {
            links: vec![togle_session::TerminalLink {
                row: 0,
                from: 0,
                to: 4,
                url: url.into(),
            }],
            ..Default::default()
        };
        phone
            .screen
            .receive_marked(frame(vec![row("Docs")]), Some(place), marks, None);
    };
    let at = pos2(5., 5.);
    show(&mut phone, "https://a.test");
    phone.frame(Vec::new());
    phone.press(at);
    show(&mut phone, "https://b.test");
    phone.lift(at);
    assert_eq!(phone.seen(), Viewed::default());
    phone.tap(at);
    let seen = phone.seen();
    assert_eq!(seen.link.as_deref(), Some("https://b.test/"));
    assert!(!seen.tapped && seen.click.is_none() && seen.keys.is_none());
    phone.press(at);
    phone.wait(&Host::new(0), 0.55);
    phone.lift(at);
    let seen = phone.seen();
    assert!(seen.held.is_some() && seen.link.is_none() && seen.click.is_none());
    phone.press(at);
    let moved = at + vec2(0., 75.);
    phone.frame(vec![Event::PointerMoved(moved)]);
    phone.lift(moved);
    let seen = phone.seen();
    assert!(seen.link.is_none() && seen.click.is_none() && !seen.tapped);
}

#[test]
fn a_mouse_tap_maps_the_displayed_part_of_a_wrapped_line_to_the_host() {
    let host = Host::new(2);
    let mut phone = Phone::new();
    let letters = "a".repeat(79);
    let frame = frame(vec![row("first"), row(&letters)]);
    let mut place = host.place(0);
    place.wheel = Wheel::Mouse;
    place.mouse = Some(Wheel::Mouse);
    phone.screen.live(frame.clone(), Some(place));
    phone.frame(Vec::new());
    let width = phone.screen.page.columns();
    let cell = phone.cell();
    phone.frame(Vec::new());
    let at = pos2(cell.x * 2.5, cell.y * 2.5);
    phone.tap(at);
    let seen = phone.seen();
    assert!(
        seen.tapped && seen.click.is_none(),
        "first tap opens keyboard"
    );
    phone.viewer.clicks = true;
    phone.tap(at);
    let seen = phone.seen();
    assert!(!seen.tapped && seen.held.is_none());
    let col = width + 3;
    assert_eq!(
        seen.click.unwrap(),
        format!("\x1b[<0;{col};2M\x1b[<0;{col};2m")
    );
    phone.tap(pos2(cell.x * 6., cell.y * 0.5));
    assert!(phone.seen().click.is_none(), "padding");
    phone.tap(MIDDLE);
    assert!(phone.seen().click.is_none(), "blank area");
    phone.press(at);
    phone.viewer.types = false;
    phone.lift(at);
    assert!(phone.seen().click.is_none(), "write access lost");
    phone.viewer.types = true;
    phone.press(at);
    place.mouse = None;
    phone.screen.live(frame, Some(place));
    phone.lift(at);
    assert!(
        phone.seen().click.is_none(),
        "program stopped accepting clicks"
    );
    phone.tap(at);
    assert!(
        phone.seen().click.is_none(),
        "the program takes the wheel only"
    );
}

#[test]
fn a_new_touch_or_typing_cancels_program_scroll_waiting_for_a_slow_device() {
    let mut host = Host::new(10);
    (host.wheel, host.rows) = (Wheel::Mouse, 10);
    let mut phone = Phone::with(&host);
    for typed in [false, true] {
        phone.viewer.free = false;
        phone.swipe(&host, 220.);
        assert!(phone.screen.left > 0.);
        if typed {
            phone.screen.typed();
        } else {
            phone.tap(MIDDLE);
        }
        phone.viewer.free = true;
        phone.wait(&host, 0.3);
        assert!(phone.seen().keys.is_none());
    }
}

#[test]
fn a_cancelled_touch_cannot_turn_into_a_long_press_or_a_delayed_swipe() {
    let mut host = Host::new(10);
    (host.wheel, host.rows) = (Wheel::Mouse, 10);
    let mut phone = Phone::with(&host);
    let at = pos2(5., 5.);
    let start = || {
        vec![
            touch(1, TouchPhase::Start, at),
            Event::PointerMoved(at),
            button(at, true),
        ]
    };
    let cancel = || vec![touch(1, TouchPhase::Cancel, at), Event::PointerGone];
    phone.frame(start());
    phone.frame(cancel());
    phone.wait(&host, 0.55);
    let seen = phone.seen();
    assert!(
        seen.held.is_none() && !seen.tapped && seen.click.is_none(),
        "{seen:?}"
    );
    phone.viewer.free = false;
    phone.frame(start());
    let moved = at + vec2(0., 170.);
    phone.frame(vec![
        touch(1, TouchPhase::Move, moved),
        Event::PointerMoved(moved),
    ]);
    assert!(phone.screen.left > 0.);
    phone.frame(cancel());
    phone.viewer.free = true;
    phone.wait(&host, 0.4);
    assert!(phone.seen().keys.is_none());
    phone.swipe(&host, 200.);
    assert!(phone.seen().keys.is_some());
}

#[test]
fn a_tap_cannot_activate_a_different_row_repainted_under_the_finger() {
    let host = Host::new(1);
    let mut phone = Phone::new();
    let mut place = host.place(0);
    place.wheel = Wheel::Mouse;
    place.mouse = Some(Wheel::Mouse);
    phone.viewer.clicks = true;
    let at = pos2(5., 5.);
    phone.screen.live(frame(vec![row("Show")]), Some(place));
    phone.frame(Vec::new());
    phone.press(at);
    phone.screen.live(frame(vec![row("Stop")]), Some(place));
    phone.lift(at);
    let seen = phone.seen();
    assert!(seen.click.is_none() && !seen.tapped, "{seen:?}");
    // An update elsewhere must not eat a real tap.
    phone.press(at);
    phone
        .screen
        .live(frame(vec![row("Stop"), row("busy")]), Some(place));
    phone.lift(at);
    assert!(phone.seen().click.is_some());
}

#[test]
fn a_label_moving_into_an_empty_cell_cancels_a_tap() {
    let mut phone = Phone::new();
    phone.viewer.clicks = true;
    let place = ScreenPlace {
        wheel: Wheel::Mouse,
        mouse: Some(Wheel::Mouse),
        ..Default::default()
    };
    let mut cells = row("A B");
    cells[1].text.clear();
    phone.screen.live(frame(vec![cells.clone()]), Some(place));
    phone.frame(Vec::new());
    let at = pos2(5., 5.);
    phone.press(at);
    cells.swap(0, 1);
    phone.screen.live(frame(vec![cells]), Some(place));
    phone.lift(at);
    let seen = phone.seen();
    assert!(seen.click.is_none() && !seen.tapped, "{seen:?}");
    phone.tap(at);
    assert!(phone.seen().click.is_some(), "the next tap works");
}

#[test]
fn a_drag_cannot_cross_a_change_of_program_or_access() {
    for mode_change in [false, true] {
        let mut host = Host::new(10);
        (host.wheel, host.rows) = (Wheel::Mouse, 10);
        let mut phone = Phone::with(&host);
        phone.viewer.free = false;
        phone.press(MIDDLE);
        phone.frame(vec![Event::PointerMoved(MIDDLE + vec2(0., 60.))]);
        assert!(phone.screen.left > 0.);
        if mode_change {
            host.wheel = Wheel::Arrows;
            phone.live(&host);
        } else {
            phone.viewer.types = false;
            phone.frame(Vec::new());
            phone.viewer.types = true;
        }
        phone.viewer.free = true;
        let at = MIDDLE + vec2(0., 140.);
        phone.frame(vec![Event::PointerMoved(at)]);
        phone.lift(at);
        phone.wait(&host, 0.3);
        assert!(phone.seen().keys.is_none());
        phone.swipe(&host, 200.);
        assert!(phone.seen().keys.is_some(), "the next swipe works");
    }
}

#[test]
fn a_swipe_on_a_full_screen_program_goes_to_the_program() {
    let mut host = Host::new(12);
    (host.wheel, host.rows) = (Wheel::Mouse, 20);
    let mut phone = Phone::with(&host);
    let turned = |keys: &str| (keys.matches("[<64").count(), keys.matches("[<65").count());
    phone.swipe(&host, 200.);
    let keys = phone.seen().keys.unwrap();
    let (up, down) = turned(&keys);
    assert!(up >= 2 && down == 0, "{keys:?}");
    // The cell under the finger, counted from 1.
    let first = keys.split('M').next().unwrap();
    let cell = first.split(';').skip(1).map(|part| part.parse().unwrap());
    let cell: Vec<u16> = cell.collect();
    assert_eq!(cell[0], (200. / phone.cell().x) as u16 + 1);
    assert!((5..=20).contains(&cell[1]), "{first:?}");
    // It goes on for a while, like any other page.
    phone.wait(&host, 1.);
    assert!(turned(&phone.seen().keys.unwrap()).0 >= 2);
    phone.wait(&host, 2.);
    phone.seen();
    phone.swipe(&host, -200.);
    let keys = phone.seen().keys.unwrap();
    assert!(turned(&keys).1 >= 2 && turned(&keys).0 == 0, "{keys:?}");
    phone.wait(&host, 3.);
    phone.seen();

    // Steps wait until the program has the ones before.
    phone.viewer.free = false;
    phone.swipe(&host, 200.);
    assert_eq!(phone.seen().keys, None);
    phone.viewer.free = true;
    phone.frame(Vec::new());
    assert!(turned(&phone.seen().keys.unwrap()).0 >= 2);
    phone.wait(&host, 3.);
    phone.seen();

    // A phone that may not type sends nothing, also not what still waited.
    phone.viewer.free = false;
    phone.swipe(&host, 200.);
    (phone.viewer.types, phone.viewer.free) = (false, true);
    phone.swipe(&host, 200.);
    phone.wait(&host, 3.);
    let seen = phone.seen();
    assert_eq!((seen.keys, seen.latest), (None, false));
    assert!(seen.turn.is_none(), "this host has no pages to turn");
}

#[test]
fn a_program_gets_a_step_for_each_row_of_the_finger() {
    let mut host = Host::new(12);
    let mut swiped = |wheel, step: &str| {
        (host.wheel, host.rows) = (wheel, 20);
        let mut phone = Phone::with(&host);
        let mut at = MIDDLE - vec2(0., 100.);
        phone.press(at);
        let (mut under, mut rows) = (0, 0);
        for tick in 0..240 {
            match tick {
                0..16 => {
                    at.y += 12.5;
                    phone.frame(vec![Event::PointerMoved(at)]);
                }
                16 => phone.lift(at),
                _ => phone.frame(Vec::new()),
            }
            if let Some(keys) = phone.seen().keys {
                rows += keys.matches(step).count();
            }
            if tick == 15 {
                under = rows;
            }
        }
        // The page glides on after the finger.
        assert!(rows > under, "{rows} {under}");
        (under, (200. / phone.cell().y) as usize)
    };
    for (wheel, step) in [(Wheel::Mouse, "[<64"), (Wheel::Arrows, "[A")] {
        let (steps, rows) = swiped(wheel, step);
        assert!((rows - 1..=rows).contains(&steps), "{steps} of {rows}");
    }
}

#[test]
fn a_program_that_is_higher_than_the_view_moves_first() {
    let mut host = Host::new(12);
    host.wheel = Wheel::Arrows;
    // Every row takes three on the phone.
    let wide = "words ".repeat(16);
    let mut rows: Vec<_> = (10..30).map(|n| row(&format!("{n} {wide}"))).collect();
    rows.truncate(host.rows);
    let mut screen = frame(rows);
    screen.cursor = Some((0, 2));
    let mut place = host.place(0);
    place.kept = 0;
    let mut phone = Phone::new();
    phone.screen.live(screen.clone(), Some(place));
    phone.frame(Vec::new());
    // An editor opens with its cursor in view.
    phone.screen.live(screen.clone(), Some(place));
    phone.frame(Vec::new());
    assert_eq!(phone.rows()[0].0.split(' ').next(), Some("10"));
    assert_eq!(phone.rows()[0].1, 0.);
    // The rest of its screen comes first, then the program gets the swipe.
    phone.swipe(&host, -300.);
    assert_eq!(phone.seen().keys, None);
    phone.wait(&host, 3.);
    assert!(phone.screen.page.at_end());
    let keys = phone.seen().keys.unwrap();
    assert!(
        keys.starts_with("\x1b[B") && !keys.contains("\x1b[A"),
        "{keys:?}"
    );
    let last = phone.rows();
    assert!(last.iter().any(|(words, _)| words.starts_with("29")));
    // No button lies over an editor. What someone types shows its cursor.
    phone.swipe(&host, 200.);
    phone.wait(&host, 0.2);
    phone.tap(pos2(195., 570. - 36.));
    assert!(!phone.seen().latest);
    phone.screen.to_latest();
    phone.screen.typed();
    phone.frame(Vec::new());
    assert_eq!(phone.rows()[0].0.split(' ').next(), Some("10"));
    // It follows the cursor to the last row.
    screen.cursor = Some((0, 19));
    phone.screen.live(screen, Some(place));
    phone.frame(Vec::new());
    assert!(
        phone
            .rows()
            .iter()
            .any(|(words, _)| words.starts_with("29"))
    );
}

/// An agent that fills the screen, on a host that lets it draw for the phone.
struct Agent {
    lines: u64,
    /// The phone shows the screen of the PC meanwhile, which is wider.
    works: bool,
    /// How many lines each drawing had. The first one has the number 1.
    drawings: Vec<u64>,
    asked: Vec<Load>,
}

impl Agent {
    const ROWS: u64 = 32;
    const WIDTH: usize = 40;

    fn new(lines: u64) -> Self {
        Self {
            lines,
            works: false,
            drawings: vec![lines],
            asked: Vec::new(),
        }
    }

    fn writes(&mut self, lines: u64) {
        (self.lines, self.works) = (self.lines + lines, true);
    }

    fn rests(&mut self) {
        self.works = false;
        self.drawings.push(self.lines);
    }

    fn part(&self, drawing: u64, back: u32) -> (Frame, ScreenPlace) {
        let (lines, width) = match drawing {
            togle_session::NEW_DRAWING => (self.lines, COLUMNS),
            drawing => (self.drawings[drawing as usize - 1], Self::WIDTH),
        };
        let kept = lines - Self::ROWS;
        let back = back.min(kept as u32);
        let first = kept - u64::from(back);
        let rows = (first..first + Self::ROWS).map(|number| {
            let mut cells = row(&number.to_string());
            cells.truncate(width);
            cells
        });
        let place = ScreenPlace {
            scrolled: 1_000_000,
            kept,
            back,
            drawing: Some(drawing),
            ..ScreenPlace::default()
        };
        (frame(rows.collect()), place)
    }

    fn screen(&self) -> (Frame, ScreenPlace) {
        let newest = self.drawings.len() as u64;
        self.part(if self.works { 0 } else { newest }, 0)
    }

    fn answer(&mut self, load: Load) -> (Frame, ScreenPlace) {
        self.asked.push(load);
        if load.drawing == Some(togle_session::NEW_DRAWING) {
            self.drawings.push(self.lines);
        }
        let known = load.drawing.filter(|drawing| {
            (1..=self.drawings.len() as u64).contains(drawing)
                && self.drawings[*drawing as usize - 1] > 0
        });
        self.part(known.unwrap_or(self.drawings.len() as u64), load.rows)
    }
}

impl Phone {
    fn shows_agent(&mut self, agent: &Agent) {
        let (frame, place) = agent.screen();
        self.screen.live(frame, Some(place));
        self.frame(Vec::new());
    }

    fn waits(&mut self, agent: &mut Agent, seconds: f64) {
        let end = self.time + seconds;
        while self.time < end {
            self.frame(Vec::new());
            if let Some((_, load)) = self.asked.take_if(|(at, _)| *at <= self.time) {
                let (frame, place) = agent.answer(load);
                self.screen.add(frame, place);
            }
        }
    }

    fn goes(&mut self, down: f32) {
        self.swipe(&Host::new(0), down);
    }
}

#[test]
fn a_drawing_stands_still_while_someone_reads_in_it() {
    let mut agent = Agent::new(400);
    let mut phone = Phone::new();
    phone.shows_agent(&agent);
    phone.waits(&mut agent, 3.);
    assert_eq!(phone.numbers().last(), Some(&399));
    phone.goes(300.);
    phone.waits(&mut agent, 3.);
    let before = phone.rows();
    assert!(phone.numbers().last() < Some(&399));

    // The agent goes on, first on the screen of the PC and then for the phone.
    agent.writes(50);
    phone.shows_agent(&agent);
    assert_eq!(phone.rows(), before);
    agent.rests();
    phone.shows_agent(&agent);
    phone.waits(&mut agent, 3.);
    assert_eq!(phone.rows(), before);
    // Further up there are the lines of the same drawing.
    phone.goes(600.);
    phone.waits(&mut agent, 3.);
    assert!(phone.numbers()[0] < 350);
    assert!(agent.asked.iter().all(|load| load.drawing == Some(1)));

    // The newest lines are there once someone is back at the end.
    for _ in 0..12 {
        phone.goes(-500.);
        phone.waits(&mut agent, 0.5);
    }
    assert_eq!(phone.numbers().last(), Some(&449));
    assert!(!phone.screen.is_away());
    phone.waits(&mut agent, 3.);
    phone.goes(500.);
    phone.waits(&mut agent, 3.);
    phone.numbers();
    assert_eq!(agent.asked.last().unwrap().drawing, Some(2));
}

#[test]
fn whoever_goes_up_while_an_agent_works_gets_a_new_drawing() {
    let mut agent = Agent::new(400);
    let mut phone = Phone::new();
    phone.shows_agent(&agent);
    phone.waits(&mut agent, 3.);
    let asked = agent.asked.len();
    agent.writes(80);
    phone.shows_agent(&agent);
    phone.waits(&mut agent, 3.);
    assert_eq!(agent.asked.len(), asked, "nobody goes up");
    assert_eq!(phone.numbers().last(), Some(&479));

    // Six rows up, without a slide after it.
    let row = phone.screen.page.row_height();
    phone.screen.page.swipe(-6. * row, false);
    phone.waits(&mut agent, 3.);
    let first = agent.asked[asked];
    assert_eq!((first.rows, first.drawing), (0, Some(0)));
    let read = agent.drawings.len() as u64;
    let others = agent.asked[asked + 1..].iter();
    assert!(others.clone().count() > 0);
    assert!(others.clone().all(|load| load.drawing == Some(read)));
    // They are six rows above the end, and every line is there.
    let last = *phone.numbers().last().unwrap();
    assert!((473..=474).contains(&last), "{last}");
    let before = phone.rows();
    agent.writes(9);
    phone.shows_agent(&agent);
    phone.waits(&mut agent, 3.);
    assert_eq!(phone.rows(), before);
    // Typing leads back to the screen as it is now.
    phone.screen.typed();
    assert_eq!(phone.numbers().last(), Some(&488));
}

#[test]
fn a_drawing_that_the_host_forgot_gives_way_to_a_new_one() {
    let mut agent = Agent::new(400);
    let mut phone = Phone::new();
    phone.shows_agent(&agent);
    phone.waits(&mut agent, 3.);
    phone.goes(300.);
    phone.waits(&mut agent, 3.);
    agent.drawings[0] = 0;
    agent.writes(30);
    phone.goes(900.);
    phone.waits(&mut agent, 6.);
    phone.numbers();
    let read = agent.asked.last().unwrap().drawing;
    assert_eq!(read, Some(agent.drawings.len() as u64));
}

#[test]
fn an_older_host_shows_other_lines_after_a_swipe_at_the_edge() {
    let host = Host::new(300);
    let mut phone = Phone::new();
    let (live, _) = host.screen(0);
    phone.screen.live(live, None);
    phone.wait(&host, 5.);
    assert_eq!(phone.asks, 0, "it cannot send lines by number");
    // The live screen is a little higher than the view.
    phone.swipe(&host, 60.);
    phone.wait(&host, 3.);
    assert_eq!(phone.seen().turn, None);
    assert_eq!(phone.rows()[0], (line(268), 0.));
    phone.swipe(&host, 40.);
    phone.wait(&host, 1.);
    assert_eq!(phone.seen().turn, None, "too short");
    phone.swipe(&host, 100.);
    let seen = phone.seen();
    assert_eq!((seen.turn, seen.keys), (Some(Turn::Earlier), None));
    // The earlier screen comes in place of the live one.
    let (earlier, _) = host.screen(6);
    phone.screen.live(earlier, None);
    phone.viewer.away = true;
    phone.wait(&host, 1.);
    assert_eq!(phone.rows()[0].0, line(262));
    assert_eq!(phone.seen().turn, None, "once for each swipe");
    phone.swipe(&host, -400.);
    phone.wait(&host, 1.);
    assert_eq!(phone.seen().turn, Some(Turn::Later));
    phone.tap(pos2(195., 570. - 36.));
    assert!(phone.seen().latest, "the way back to the live screen");
}

#[test]
fn typing_shows_the_end_again() {
    let host = Host::new(500);
    let mut phone = Phone::with(&host);
    phone.wait(&host, 3.);
    phone.swipe(&host, 300.);
    phone.wait(&host, 0.2);
    assert!(!phone.screen.is_still());
    phone.screen.typed();
    phone.wait(&host, 0.5);
    assert_eq!(phone.numbers().last(), Some(&499));
}

/// A card about the prompt stands below its line.
#[test]
fn the_line_with_the_cursor_has_a_place_only_at_the_end() {
    let host = Host::new(400);
    let mut phone = Phone::new();
    assert_eq!(phone.screen.cursor_end(), None, "nothing shows yet");
    phone.live(&host);
    phone.wait(&host, 3.);
    let row = phone.screen.page.row_height();
    let last = phone.finds("399").unwrap();
    let end = phone.screen.cursor_end().unwrap();
    assert!((end - last - row).abs() < 0.5, "{end}, {last}");
    phone.swipe(&host, 300.);
    phone.wait(&host, 3.);
    assert!(phone.screen.is_away());
    assert_eq!(phone.screen.cursor_end(), None, "someone reads further up");
    phone.screen.typed();
    phone.wait(&host, 0.5);
    let again = phone.screen.cursor_end().unwrap();
    assert!((again - end).abs() < 0.5, "{again}, {end}");
}

#[test]
fn a_frozen_part_stays_while_the_terminal_goes_on() {
    let mut host = Host::new(500);
    let mut phone = Phone::with(&host);
    phone.wait(&host, 3.);
    let copy = |phone: &Phone, first: usize, last: usize| {
        let mut words = String::new();
        let mut marked = Selection::default();
        marked.start(first, last);
        let _ = phone.ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                words = phone.screen.freeze(ui).unwrap().text(&marked);
            });
        });
        words
    };
    let width = phone.screen.page.columns();
    // A line that the phone breaks is still one line.
    let first = format!("468\n469\n{}\n471", line(470));
    assert_eq!(copy(&phone, 0, 5 * width - 1), first);
    phone.frame(Vec::new());
    phone.swipe(&host, 300.);
    phone.wait(&host, 3.);
    host.printed += 30;
    phone.live(&host);
    phone.frame(Vec::new());
    let first = phone.rows()[0].0.clone();
    assert_eq!(copy(&phone, 0, width - 1), first);
}

fn key(task: &str, pane: Option<&str>) -> TerminalKey {
    TerminalKey {
        host: "vps".into(),
        task: task.into(),
        pane: pane.map(str::to_owned),
    }
}

#[test]
fn a_terminal_is_there_at_once_when_someone_comes_back() {
    let kept = KeptScreens::default();
    let host = Host::new(700);
    let mut phone = Phone::new();
    let mut open = kept.open(key("a", None));
    assert!(open.is_empty(), "the first time there is nothing to show");
    let (screen, place) = host.screen(0);
    open.live(screen, Some(place));
    std::mem::swap(&mut phone.screen, &mut open);
    phone.wait(&host, 3.);
    phone.swipe(&host, 300.);
    phone.wait(&host, 3.);
    std::mem::swap(&mut phone.screen, &mut open);
    let lines = open.page.lines().len();
    assert!(lines > 60);

    // Another tab, and back.
    open.turn(key("a", Some("pane/b")));
    assert!(open.is_empty());
    open.turn(key("a", None));
    assert!(!open.is_empty());
    // The same one again, after a lost connection.
    open.turn(key("a", None));
    assert!(!open.is_empty());
    phone.screen = std::mem::take(&mut *open);
    phone.viewer.loads = false;
    phone.wait(&host, 0.1);
    assert_eq!(phone.numbers().last(), Some(&699), "it begins at the end");
    assert_eq!(phone.screen.page.lines().len(), lines);
    // The host answers, and the page goes on from there.
    let later = Host::new(705);
    phone.live(&later);
    phone.viewer.loads = true;
    phone.wait(&later, 3.);
    assert_eq!(phone.numbers().last(), Some(&704));
}

#[test]
fn someone_who_reads_stays_there_while_the_terminal_connects_again() {
    let kept = KeptScreens::default();
    let mut host = Host::new(700);
    let mut phone = Phone::new();
    let mut open = kept.open(key("a", None));
    let (screen, place) = host.screen(0);
    open.live(screen, Some(place));
    std::mem::swap(&mut phone.screen, &mut open);
    phone.wait(&host, 3.);
    phone.swipe(&host, 300.);
    phone.wait(&host, 3.);
    let before = phone.rows();
    assert!(!before.iter().any(|(words, _)| words.starts_with("699")));
    std::mem::swap(&mut phone.screen, &mut open);

    open.stay();
    drop(open);
    let mut open = kept.open(key("a", None));
    std::mem::swap(&mut phone.screen, &mut open);
    phone.viewer.loads = false;
    phone.wait(&host, 1.);
    assert_eq!(phone.rows(), before, "before the host answers");
    // It printed more meanwhile, and sends its newest screen first.
    host.printed += 90;
    phone.live(&host);
    phone.viewer.loads = true;
    phone.wait(&host, 3.);
    assert_eq!(phone.rows(), before);
    std::mem::swap(&mut phone.screen, &mut open);

    // Whoever leaves the page finds its end the next time.
    drop(open);
    let mut open = kept.open(key("a", None));
    std::mem::swap(&mut phone.screen, &mut open);
    phone.wait(&host, 1.);
    assert_eq!(phone.numbers().last(), Some(&789));
}

#[test]
fn a_terminal_that_may_not_be_shown_is_forgotten_for_good() {
    let kept = KeptScreens::default();
    let shown = |key: TerminalKey| {
        let mut open = kept.open(key);
        let was = !open.is_empty();
        let (screen, place) = Host::new(50).screen(0);
        open.live(screen, Some(place));
        was
    };
    for task in ["a", "b"] {
        assert!(!shown(key(task, None)) && !shown(key(task, Some("pane/x"))));
    }
    // The host does not grant one agent any more.
    kept.forget(|key| key.task == "a");
    assert!(!shown(key("a", None)) && !shown(key("a", Some("pane/x"))));
    assert!(shown(key("b", None)) && shown(key("b", Some("pane/x"))));
    // The terminal is open while its access ends. It does not come back.
    let mut open = kept.open(key("b", None));
    let (screen, place) = Host::new(50).screen(0);
    open.live(screen.clone(), Some(place));
    kept.forget(|key| key.host == "vps");
    drop(open);
    assert!(!shown(key("b", None)));
    // It closed while someone looked at it.
    let mut open = kept.open(key("b", None));
    open.live(screen, Some(place));
    open.forget();
    assert!(open.is_empty());
    drop(open);
    assert!(!shown(key("b", None)));
    // Only the last ones stay.
    for index in 0..20 {
        shown(key(&format!("task {index}"), None));
    }
    assert!(!shown(key("b", None)) && !shown(key("task 3", None)));
    assert!(shown(key("task 19", None)));
}

/// The letters under a marker pen in the rows in view.
fn marked(phone: &Phone) -> String {
    let frame = phone.screen.marked();
    let cells = frame.iter().flat_map(|frame| frame.rows.iter().flatten());
    let marked = cells.filter(|cell| cell.foreground == Rgb(0, 0, 0));
    let words: String = marked.map(|cell| cell.text.as_str()).collect();
    words.replace(' ', "")
}

#[test]
fn a_search_goes_up_from_the_end_and_loads_the_lines_of_the_host() {
    let host = Host::new(400);
    let mut phone = Phone::with(&host);
    phone.search(&host, "17");
    assert!(phone.shows("317") && marked(&phone).contains("17"));
    for number in ["217", "179", "178"] {
        phone.enter(&host);
        assert!(phone.shows(number), "{number}: {:?}", phone.rows());
    }
    // Every line that has the words is there, and nobody types into the
    // program meanwhile.
    assert_eq!(phone.seen().keys, None);
}

#[test]
fn a_search_without_a_result_leads_back_to_where_it_began() {
    let host = Host::new(300);
    let mut phone = Phone::with(&host);
    phone.search(&host, "xyz");
    let rows = phone.rows();
    assert!(!phone.screen.is_away() && phone.shows("299"), "{rows:?}");
    assert!(marked(&phone).is_empty());
    // It read everything that the host still has.
    assert!(
        phone.came.contains_key(&0),
        "{:?}",
        phone.came.keys().next()
    );
    phone.screen.look_for_words();
    assert!(!phone.screen.finds_words());
}

#[test]
fn a_place_that_wraps_on_the_phone_is_marked_in_both_rows() {
    let host = Host::new(36);
    let mut phone = Phone::with(&host);
    phone.search(&host, "words that do not fit the width of a phone");
    assert!(phone.shows("35 and"));
    let words = marked(&phone);
    assert!(
        words.starts_with("wordsthatdonotfitthewidthofaphone"),
        "{words}"
    );
}

/// A line of the output goes on in the next row of the phone. A program that
/// fills the screen has rows of its own, and the phone shows the part with the
/// cursor. A tap still finds the right cell.
#[test]
fn only_the_rows_of_a_program_that_fills_the_screen_stay_whole() {
    let room = Room {
        columns: 20,
        row: 16.,
        height: 320.,
    };
    let words: String = ('a'..='z').cycle().take(COLUMNS).collect();
    let mut wide = frame(vec![row(&words), row("second")]);
    for (cursor, from) in [(None, 0), (Some((29, 1)), 10)] {
        wide.cursor = cursor;
        for fills in [false, true] {
            let mut phone = Scrollback::default();
            let place = ScreenPlace {
                wheel: Wheel::Mouse,
                mouse: Some(Wheel::Mouse),
                fills,
                ..Default::default()
            };
            phone.live(wide.clone(), Some(place));
            phone.page.fit(room);
            let shown = phone.page.look().0.clone();
            let text = |y: usize| -> String {
                let row = shown.rows[y].iter();
                row.map(|cell| cell.text.as_str()).collect()
            };
            if fills {
                assert_eq!(shown.rows.len(), 2);
                assert_eq!(text(0), words[from..from + 20]);
                let tapped = phone.page.click_at(3, 0).unwrap();
                assert_eq!(tapped.cell, (from as u16 + 3, 0));
                assert_eq!(shown.cursor, cursor.map(|_| (19, 1)));
            } else {
                assert_eq!(shown.rows.len(), COLUMNS.div_ceil(20) + 1 + from / 10);
                assert_eq!(
                    (text(0), text(1)),
                    (words[..20].into(), words[20..40].into())
                );
            }
        }
    }
}
