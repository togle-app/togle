//! A window that keeps the page of the tree beside one that makes it again in
//! every frame. Both have to look and to act the same. How often a page is
//! made is counted, because no picture shows it.
use super::super::*;
use crate::theme;
use egui::{
    CentralPanel, Context, Event, Frame, FullOutput, Key, Modifiers, MouseWheelUnit, PointerButton,
    Pos2, RawInput, Rect, Shape, Theme, Ui, Vec2, pos2, vec2,
};
use std::rc::Rc;
use togle_session::Provider;

struct Window {
    ctx: Context,
    /// None makes the page again in every frame.
    kept: Option<Kept>,
    time: f64,
}

struct Shown {
    seen: Seen<TreeAction>,
    /// The row that has the focus.
    focus: Option<String>,
    out: FullOutput,
}

impl Shown {
    /// The middle of the row of this session.
    fn at(&self, session: usize) -> Pos2 {
        let place = self.seen.place(format!("row-{session}"));
        place.expect("the session has a row").center()
    }
}

impl Window {
    fn new(kept: Option<Kept>) -> Self {
        let ctx = Context::default();
        #[cfg(feature = "terminal-accessibility")]
        ctx.enable_accesskit();
        theme::apply_desktop(&ctx);
        ctx.set_theme(Theme::Dark);
        Self {
            ctx,
            kept,
            time: 0.,
        }
    }

    fn frame(&mut self, tree: &Rc<Tree>, room: Vec2, events: Vec<Event>) -> Shown {
        self.time += 0.03;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 700.))),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        let kept = &mut self.kept;
        let mut last = None;
        let out = self.ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let p = theme::palette(ui.visuals());
                let rect = Rect::from_min_size(pos2(10., 40.), room);
                let mut seen = match kept {
                    Some(kept) => kept.show(ui, rect, p, tree),
                    None => crate::view::show(ui, rect, sidebar(p, tree)),
                };
                seen.actions.extend(keys(ui, &seen, tree));
                let focus = focus(ui, &seen, tree);
                last = Some((seen, focus));
            });
        });
        let (seen, focus) = last.expect("the window was drawn");
        Shown { seen, focus, out }
    }

    fn made(&self) -> usize {
        self.kept.as_ref().expect("it keeps its page").0.made
    }

    fn placed(&self) -> usize {
        self.kept.as_ref().expect("it keeps its page").0.placed()
    }
}

fn focus(ui: &Ui, seen: &Seen<TreeAction>, tree: &Tree) -> Option<String> {
    let id = ui.memory(|memory| memory.focused())?;
    let folders = tree.computers.iter().flat_map(|one| &one.branches);
    let rows = folders.flat_map(|one| match one {
        Branch::Folder(one) => &one.branches[..],
        _ => &[],
    });
    let mut keys = rows.filter_map(|row| match row {
        Branch::Session(row) => Some(&row.key),
        _ => None,
    });
    let key = keys.find(|key| seen.answer(key).is_some_and(|answer| answer.id == id));
    key.cloned()
}

struct Both {
    kept: Window,
    fresh: Window,
    room: Vec2,
}

impl Both {
    fn new() -> Self {
        Self {
            kept: Window::new(Some(Kept::default())),
            fresh: Window::new(None),
            room: vec2(240., 600.),
        }
    }

    fn each(&mut self, change: impl Fn(&Context)) {
        change(&self.kept.ctx);
        change(&self.fresh.ctx);
    }

    /// The next frame of both, which must not differ in anything.
    #[track_caller]
    fn frame(&mut self, tree: &Rc<Tree>, events: Vec<Event>) -> Shown {
        let kept = self.kept.frame(tree, self.room, events.clone());
        let fresh = self.fresh.frame(tree, self.room, events);
        let time = self.kept.time;
        assert_eq!(kept.seen.actions, fresh.seen.actions, "at {time}");
        assert_eq!(kept.focus, fresh.focus, "at {time}");
        same(&kept.out, &fresh.out, time);
        kept
    }

    #[track_caller]
    fn click(&mut self, tree: &Rc<Tree>, at: Pos2) -> Vec<TreeAction> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(tree, vec![Event::PointerMoved(at)]);
        self.frame(tree, vec![button(true)]);
        self.frame(tree, vec![button(false)]).seen.actions
    }

    #[track_caller]
    fn key(&mut self, tree: &Rc<Tree>, key: Key) -> Shown {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        self.frame(tree, vec![event(true), event(false)]);
        // A new focus shows in the frame after the key.
        self.frame(tree, vec![])
    }
}

/// The same picture, the same words for a screen reader and the same pointer.
#[track_caller]
fn same(one: &FullOutput, other: &FullOutput, time: f64) {
    let shapes = one.shapes.iter().zip(&other.shapes);
    for (at, (one, other)) in shapes.enumerate() {
        assert!(one == other, "shape {at} at {time}: {one:?} and {other:?}");
    }
    assert_eq!(one.shapes.len(), other.shapes.len(), "at {time}");
    assert!(one.platform_output == other.platform_output, "at {time}");
}

fn says(out: &FullOutput, words: &str) -> bool {
    fn has(shape: &Shape, words: &str) -> bool {
        match shape {
            Shape::Vec(all) => all.iter().any(|shape| has(shape, words)),
            Shape::Text(text) => text.galley.text().contains(words),
            _ => false,
        }
    }
    out.shapes.iter().any(|one| has(&one.shape, words))
}

fn row(at: usize) -> Session {
    let states = [
        None,
        Some(State::Working),
        Some(State::Ready),
        Some(State::Waiting),
        Some(State::Watching),
        None,
        Some(State::Paused),
        Some(State::Offline),
        None,
        Some(State::Done),
    ];
    Session {
        key: format!("row-{at}"),
        mark: (at % 5 != 4).then(|| Provider::Claude.into()),
        symbol: match at % 5 {
            3 => Symbol::Tasks,
            _ => Symbol::Terminal,
        },
        title: format!("Release note {at}"),
        account: "Work".into(),
        geni: false,
        state: states[at % 10],
        fresh: at % 10 == 5,
        queued_start: false,
        phase: at as f32 / 16.,
        tip: "Agent · Claude · Work".into(),
        chosen: at == 2,
        seek: false,
        held: false,
    }
}

/// Folders with ten sessions each, which have every state among them.
fn work(sessions: usize) -> Tree {
    let folders = (0..sessions).step_by(10).map(|first| {
        let name = format!("project-{}", first / 10);
        Branch::Folder(Folder {
            key: name.clone(),
            label: format!("{name} on This computer"),
            tip: format!("/work/{name}"),
            symbol: Symbol::Folder,
            pinned: first == 0,
            open: true,
            bare: false,
            aimed: false,
            starters: Some(Starters {
                folder: name.clone(),
                computer: "This computer".into(),
                terminal: Ok(()),
                agent: Err("No agent is installed".into()),
            }),
            name,
            branches: (first..sessions.min(first + 10))
                .map(|at| Branch::Session(row(at)))
                .collect(),
        })
    });
    let mut branches: Vec<_> = folders.collect();
    branches.push(Branch::Line(Line {
        key: "older".into(),
        symbol: Some(Symbol::Clock),
        words: "Show older sessions".into(),
        press: true,
    }));
    Tree {
        computers: vec![Computer {
            key: "here".into(),
            symbol: Symbol::Monitor,
            name: "This computer".into(),
            live: true,
            tip: "This computer · Online".into(),
            open: true,
            branches,
        }],
    }
}

fn rows(tree: &mut Tree, folder: usize) -> &mut Vec<Branch> {
    match &mut tree.computers[0].branches[folder] {
        Branch::Folder(folder) => &mut folder.branches,
        _ => panic!("no folder"),
    }
}

fn session(tree: &mut Tree, at: usize) -> &mut Session {
    match &mut rows(tree, at / 10)[at % 10] {
        Branch::Session(row) => row,
        _ => panic!("no session"),
    }
}

#[test]
fn a_tree_that_shows_the_same_is_laid_out_once() {
    for sessions in [40, 200] {
        let mut window = Window::new(Some(Kept::default()));
        let room = vec2(240., 600.);
        let tree = Rc::new(work(sessions));
        for frame in 0..20 {
            // The pointer goes over the rows, and signs move.
            let to = Event::PointerMoved(pos2(100., 100. + 20. * frame as f32));
            window.frame(&tree, room, vec![to]);
        }
        assert_eq!(window.made(), 1, "{sessions} sessions");
        // The same rows from a newer report.
        for _ in 0..5 {
            window.frame(&Rc::new(work(sessions)), room, vec![]);
        }
        assert_eq!(window.made(), 1, "{sessions} sessions");
    }
}

#[test]
fn a_kept_tree_looks_and_acts_like_one_that_is_made_in_each_frame() {
    for look in [Theme::Dark, Theme::Light] {
        let mut both = Both::new();
        both.each(|ctx| ctx.set_theme(look));
        let tree = Rc::new(work(40));
        let begin = both.frame(&tree, vec![]);
        let (four, six) = (begin.at(4), begin.at(6));
        let made = both.kept.made();
        let next = both.frame(&tree, vec![]);
        assert!(begin.out.shapes != next.out.shapes, "the signs stand still");

        // The same row takes more than one press.
        let press = TreeAction::Session("row-4".into());
        for _ in 0..2 {
            let pressed = both.click(&tree, four);
            assert_eq!(pressed, std::slice::from_ref(&press));
        }

        // egui shows no words to a pointer that moved less than 0.1 seconds
        // after a press, and that lasts until it moves again.
        for _ in 0..4 {
            both.frame(&tree, vec![]);
        }

        // The words beside the pointer come after a while, and also again.
        for _ in 0..2 {
            let mut told = false;
            both.frame(&tree, vec![Event::PointerMoved(six)]);
            for _ in 0..60 {
                let shown = both.frame(&tree, vec![]);
                told |= says(&shown.out, "Release note 6 · Agent · Claude · Work");
            }
            assert!(told, "nothing says what the row is");
            both.frame(&tree, vec![Event::PointerGone]);
        }

        // To the end of the list and a part of the way back.
        both.frame(&tree, vec![Event::PointerMoved(six)]);
        for turn in [-300., -900., 200.] {
            both.frame(
                &tree,
                vec![Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0., turn),
                    modifiers: Modifiers::NONE,
                }],
            );
            for _ in 0..12 {
                both.frame(&tree, vec![]);
            }
        }
        let pressed = both.click(&tree, six);
        assert!(!pressed.is_empty(), "nothing is below the pointer");

        for _ in 0..8 {
            both.key(&tree, Key::Tab);
        }
        assert_eq!(both.kept.made(), made, "it was laid out for nothing");
    }
}

#[test]
fn the_letters_of_a_row_are_placed_once_while_it_rests() {
    let mut both = Both::new();
    let tree = Rc::new(work(200));
    let first = both.frame(&tree, vec![]);
    let placed = both.kept.placed();
    assert!((15..60).contains(&placed), "{placed} texts are in sight");
    for row in 0..8 {
        both.frame(&tree, vec![Event::PointerMoved(first.at(row))]);
    }
    assert_eq!(both.kept.placed(), placed, "nothing moved");
    let turn = Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0., -90.),
        modifiers: Modifiers::NONE,
    };
    both.frame(&tree, vec![turn]);
    for _ in 0..20 {
        both.frame(&tree, vec![]);
    }
    let after = both.kept.placed();
    assert!(after > placed, "the rows moved");
    for _ in 0..5 {
        both.frame(&tree, vec![]);
    }
    assert_eq!(both.kept.placed(), after, "they rest again");
}

/// egui begins with an empty picture of all letters when the old one is
/// almost full. The letters of a page that stays must not point into the old
/// one.
#[test]
fn the_letters_are_right_after_egui_made_their_picture_anew() {
    let mut both = Both::new();
    let tree = Rc::new(work(40));
    for _ in 0..3 {
        both.frame(&tree, vec![]);
    }
    let full = |ctx: &Context| ctx.fonts(|fonts| fonts.font_atlas_fill_ratio());
    both.each(|ctx| {
        let mut size = 60.;
        while full(ctx) <= 0.8 {
            let all: String = ('!'..='~').collect();
            let font = egui::FontId::proportional(size);
            ctx.fonts_mut(|fonts| fonts.layout_no_wrap(all, font, Color32::WHITE));
            size += 1.;
        }
    });
    let (made, placed) = (both.kept.made(), both.kept.placed());
    both.frame(&tree, vec![]);
    assert!(full(&both.kept.ctx) < 0.8, "it is still the old picture");
    assert_eq!(both.kept.made(), made, "the boxes are where they were");
    assert_eq!(both.kept.placed(), 2 * placed, "each text had to be placed");
    both.frame(&tree, vec![]);
    assert_eq!(both.kept.placed(), 2 * placed);
}

#[test]
fn what_changes_in_the_tree_shows_in_the_next_frame() {
    type Change = fn(&mut Tree);
    let changes: [(&str, Change); 15] = [
        ("works", |tree| {
            session(tree, 0).state = Some(State::Working)
        }),
        ("rests", |tree| session(tree, 1).state = None),
        ("asks", |tree| session(tree, 1).state = Some(State::Waiting)),
        ("goes away", |tree| {
            session(tree, 1).state = Some(State::Offline)
        }),
        ("is new", |tree| session(tree, 0).fresh = true),
        ("has a name", |tree| {
            session(tree, 3).title = "Ship it".into()
        }),
        ("has a task", |tree| session(tree, 0).symbol = Symbol::Tasks),
        ("is in front", |tree| {
            session(tree, 2).chosen = false;
            session(tree, 3).chosen = true;
        }),
        ("is dragged", |tree| session(tree, 3).held = true),
        ("takes one", |tree| {
            match &mut tree.computers[0].branches[1] {
                Branch::Folder(folder) => folder.aimed = true,
                _ => panic!("no folder"),
            }
        }),
        ("moves", |tree| {
            let row = rows(tree, 0).remove(4);
            rows(tree, 1).insert(2, row);
        }),
        ("ends", |tree| drop(rows(tree, 0).remove(0))),
        ("closes", |tree| match &mut tree.computers[0].branches[0] {
            Branch::Folder(folder) => folder.open = false,
            _ => panic!("no folder"),
        }),
        ("is gone", |tree| {
            tree.computers[0].live = false;
            tree.computers[0].tip = "This computer · Offline".into();
        }),
        ("can start", |tree| {
            match &mut tree.computers[0].branches[0] {
                Branch::Folder(folder) => folder.starters.as_mut().unwrap().agent = Ok(()),
                _ => panic!("no folder"),
            }
        }),
    ];
    let mut both = Both::new();
    let before = Rc::new(work(40));
    // The pointer rests on a row, also while the rows under it change.
    let three = both.frame(&before, vec![]).at(3);
    both.frame(&before, vec![Event::PointerMoved(three)]);
    for (what, change) in changes {
        let mut after = work(40);
        change(&mut after);
        let made = both.kept.made();
        both.frame(&before, vec![]);
        assert_eq!(both.kept.made(), made, "{what}: too early");
        both.frame(&Rc::new(after), vec![]);
        assert_eq!(both.kept.made(), made + 1, "{what}: too late");
        both.frame(&before, vec![]);
    }
}

#[test]
fn another_room_scale_theme_or_kind_of_window_lays_the_tree_out_again() {
    let mut both = Both::new();
    let tree = Rc::new(work(40));
    type Change = fn(&mut Both);
    let changes: [(&str, Change); 6] = [
        ("width", |both| both.room.x = 311.),
        ("height", |both| both.room.y = 420.),
        ("theme", |both| both.each(|ctx| ctx.set_theme(Theme::Light))),
        ("scale", |both| {
            both.each(|ctx| ctx.set_pixels_per_point(1.5))
        }),
        ("larger text", |both| {
            both.each(|ctx| ctx.set_zoom_factor(1.25))
        }),
        ("phone", |both| {
            both.each(|ctx| ctx.data_mut(|data| data.insert_temp(Id::new("phone"), true)));
        }),
    ];
    both.frame(&tree, vec![]);
    for (what, change) in changes {
        both.frame(&tree, vec![]);
        let made = both.kept.made();
        change(&mut both);
        // A new scale begins with the frame after this one.
        for _ in 0..3 {
            both.frame(&tree, vec![]);
        }
        assert_eq!(both.kept.made(), made + 1, "{what}");
    }
}

/// The fonts of a window can come after its first frame, and egui makes the
/// picture of all its letters again when it is full.
#[test]
fn the_letters_are_right_after_the_fonts_came_again() {
    let mut both = Both::new();
    let tree = Rc::new(work(40));
    for _ in 0..3 {
        both.frame(&tree, vec![]);
    }
    // The fonts that only help out come first.
    both.each(|ctx| {
        let mut fonts = ctx.fonts(|fonts| fonts.definitions().clone());
        for names in fonts.families.values_mut() {
            names.rotate_left(1);
        }
        ctx.set_fonts(fonts);
    });
    for _ in 0..3 {
        both.frame(&tree, vec![]);
    }
    both.each(theme::register_fonts);
    for _ in 0..3 {
        both.frame(&tree, vec![]);
    }
}

#[test]
fn two_windows_share_nothing_by_accident() {
    let tree = Rc::new(work(40));
    let (mut one, mut two) = (Both::new(), Both::new());
    two.room.x = 330.;
    two.each(|ctx| ctx.set_pixels_per_point(1.5));
    for frame in 0..6 {
        let to = |y: f32| vec![Event::PointerMoved(pos2(100., y + 20. * frame as f32))];
        one.frame(&tree, to(150.));
        two.frame(&tree, to(210.));
    }
    assert_eq!((one.kept.made(), two.kept.made()), (1, 1));

    // Even one page that goes from window to window is right in each of them.
    two.room = one.room;
    two.each(|ctx| ctx.set_pixels_per_point(1.));
    for _ in 0..4 {
        one.frame(&tree, vec![]);
        two.frame(&tree, vec![]);
        std::mem::swap(&mut one.kept.kept, &mut two.kept.kept);
    }
}

#[test]
fn the_focus_stays_on_its_session_when_a_row_above_it_goes() {
    let mut both = Both::new();
    let before = Rc::new(work(40));
    let shown = both.frame(&before, vec![]);
    let five = shown.seen.answer("row-5").expect("it is in sight").id;
    both.each(|ctx| ctx.memory_mut(|memory| memory.request_focus(five)));
    let shown = both.frame(&before, vec![]);
    assert_eq!(shown.focus.as_deref(), Some("row-5"));
    let mut after = work(40);
    rows(&mut after, 0).remove(3);
    let after = Rc::new(after);
    let shown = both.frame(&after, vec![]);
    assert_eq!(shown.focus.as_deref(), Some("row-5"));
    // The keys go on from there, right after the change.
    let shown = both.key(&after, Key::ArrowUp);
    assert_eq!(shown.focus.as_deref(), Some("row-4"));
    let shown = both.key(&after, Key::ArrowUp);
    assert_eq!(shown.focus.as_deref(), Some("row-2"), "row 3 is gone");
}

#[test]
fn a_row_that_comes_into_sight_does_so_only_once() {
    let mut both = Both::new();
    let calm = Rc::new(work(40));
    both.frame(&calm, vec![]);
    let mut tree = work(40);
    session(&mut tree, 38).seek = true;
    let tree = Rc::new(tree);
    let made = both.kept.made();
    both.frame(&tree, vec![]);
    both.frame(&tree, vec![]);
    assert_eq!(both.kept.made(), made + 2, "a jump must not come again");
    both.frame(&calm, vec![]);
    both.frame(&calm, vec![]);
    assert_eq!(both.kept.made(), made + 3);
}

const TITLES: [&str; 2] = ["Togle Stu", "Togle Opensource"];

fn queued(state: Option<State>) -> Rc<Tree> {
    let mut tree = work(10);
    for (at, name) in TITLES.iter().enumerate() {
        let item = session(&mut tree, at);
        item.mark = Some(Provider::Codex.into());
        item.title = name.to_string();
        item.queued_start = true;
        item.state = state;
    }
    Rc::new(tree)
}

fn check_labels(out: &FullOutput) {
    fn collect(shape: &Shape, labels: &mut Vec<String>) {
        match shape {
            Shape::Vec(all) => all.iter().for_each(|shape| collect(shape, labels)),
            Shape::Text(text) if !text.galley.elided => labels.push(text.galley.text().to_owned()),
            _ => {}
        }
    }
    let mut labels = vec![];
    for shape in &out.shapes {
        collect(&shape.shape, &mut labels);
    }
    for title in TITLES {
        assert!(labels.iter().any(|label| label == title), "{labels:?}");
    }
    assert_eq!(
        labels.iter().filter(|label| *label == "Continue").count(),
        2
    );
}

#[test]
fn continue_and_select_are_separate_for_both_queued_rows() {
    for (state, theme) in [(None, Theme::Dark), (Some(State::Paused), Theme::Light)] {
        let tree = queued(state);
        let mut both = Both::new();
        both.each(|ctx| {
            ctx.set_theme(theme);
            if theme == Theme::Light {
                ctx.set_pixels_per_point(1.5);
            }
        });
        for width in [196., 224., 246.] {
            // Ten points on either side and a one-point right border.
            both.room.x = width - 21.;
            let frame = both.frame(&tree, vec![]);
            check_labels(&frame.out);
            for at in [0, 1] {
                let key = format!("row-{at}");
                let title = frame.seen.place(&key).unwrap();
                let button = frame.seen.place(format!("{key}/continue")).unwrap();
                assert!(button.right() <= width - 9.);
                assert!(button.top() >= title.bottom());
                assert!(
                    button.bottom() <= frame.seen.place(format!("row-{}", at + 1)).unwrap().top()
                );
                assert_eq!(
                    both.click(&tree, title.center()),
                    [TreeAction::Session(key.clone())]
                );
                assert_eq!(
                    both.click(&tree, button.center()),
                    [TreeAction::Continue(key)]
                );
            }
            assert!(frame.seen.place("row-2/continue").is_none());
            assert!((frame.seen.place("row-2").unwrap().height() - SIDEBAR.hit).abs() <= 1.);
        }
    }
}

#[test]
fn wide_list_keeps_continue_beside_each_name() {
    let tree = queued(None);
    let window = Window::new(None);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 700.))),
        ..Default::default()
    };
    let out = window.ctx.run(input, |ctx| {
        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            let p = theme::palette(ui.visuals());
            let page = List {
                tree: &tree,
                devices: String::new(),
                search: &mut String::new(),
                show: Filter::All,
                empty: false,
                profiles: true,
            };
            let room = Room {
                window: 1024.,
                page: 640.,
                narrow: false,
                typing: false,
            };
            let seen = crate::view::show(ui, ui.max_rect(), list(p, page, room));
            for at in [0, 1] {
                let title = seen.place(format!("row-{at}")).unwrap();
                let button = seen.place(format!("row-{at}/continue")).unwrap();
                assert!(button.left() >= title.right());
                assert!((button.center().y - title.center().y).abs() <= 1.);
                assert!(button.right() <= room.page);
            }
        });
    });
    check_labels(&out);
}
