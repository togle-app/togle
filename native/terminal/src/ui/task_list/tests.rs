use super::*;
use crate::ui::{
    Icon, InboxHeader, PageBar, TaskControls, TaskRow, TaskStatus,
    meetings::{CallButton, MeetingHead, Tint},
    stage::Stage,
    task_composer,
};
use std::cell::{Cell, RefCell};
use togle_session::Service;

const TABS: [(u8, &str); 3] = [(0, "All"), (1, "Suggested"), (2, "Scheduled")];
const THINGS: [&str; 3] = ["tasks", "suggestions", "schedules"];

fn header(ui: &mut Ui, tab: u8, search: &mut ListSearch) -> ListHead<u8, bool> {
    let header = ListHeader {
        title: "Tasks",
        tabs: &TABS,
        selected: tab,
        things: THINGS[usize::from(tab)],
        tags: &[],
    };
    header.show(ui, search, |ui| {
        if tab == 2 {
            return list_button(ui, "Schedule a task", true).clicked();
        }
        let mut draft = String::new();
        task_composer(
            ui,
            Density::Desktop,
            ui.id().with("draft"),
            &mut draft,
            false,
            200,
        )
        .1
    })
}

#[test]
fn every_tab_has_its_header_in_one_place() {
    // The narrowest and the widest list.
    for width in [238., 352.] {
        let stage = Stage::new(width);
        let places = [0_u8, 1, 2].map(|tab| {
            let shown = stage.show(|ui| {
                header(ui, tab, &mut ListSearch::default());
                ui.cursor().top()
            });
            let things = THINGS[usize::from(tab)];
            let entry = if tab == 2 {
                shown.at("Schedule a task")
            } else {
                shown.at("Add a task")
            };
            let named = ["All", "Suggested", "Scheduled"].map(|name| shown.at(name));
            let tools = ["Filter", "Search"].map(|name| shown.at(&format!("{name} {things}")));
            assert!(named[2].right() <= tools[0].left(), "{width}");
            assert!(tools[1].right() <= width, "{width}");
            (named, tools, entry.center().y, shown.answer)
        });
        assert_eq!(places[0], places[1], "{width}");
        assert_eq!(places[0], places[2], "{width}");
    }
}

#[test]
fn a_search_takes_the_place_of_the_box() {
    let stage = Stage::new(300.);
    let search = RefCell::new(ListSearch::default());
    let draw = |ui: &mut Ui| {
        let head = header(ui, 2, &mut search.borrow_mut());
        (head.entry.is_some(), ui.cursor().top())
    };
    let before = stage.show(draw);
    assert!(before.answer.0 && before.has("Schedule a task"));
    stage.press("Search schedules", draw);
    assert!(search.borrow().is_open());
    let open = stage.show(draw);
    assert!(!open.answer.0 && !open.has("Schedule a task"));
    assert_eq!(open.answer.1, before.answer.1, "the rows stay in place");
    *search.borrow_mut() = ListSearch::of("backup");
    stage.press("Close search", draw);
    assert!(!search.borrow().is_open());
    assert_eq!(search.borrow().text(), "");
}

#[test]
fn a_press_names_the_tab_and_the_filter_that_someone_wants() {
    let stage = Stage::new(300.);
    let tags = [
        ("Work laptop".to_owned(), "device"),
        ("Paused".to_owned(), "status"),
    ];
    let draw = |ui: &mut Ui| {
        let header = ListHeader {
            title: "Tasks",
            tabs: &TABS,
            selected: 1,
            things: "suggestions",
            tags: &tags,
        };
        let head = header.show(ui, &mut ListSearch::default(), |_| ());
        (head.tab, head.cleared)
    };
    assert_eq!(stage.show(draw).answer, (None, None));
    assert_eq!(stage.press("Scheduled", draw), (Some(2), None));
    assert_eq!(stage.press("Suggested", draw), (None, None));
    assert_eq!(stage.press("Clear status · Paused", draw), (None, Some(1)));
}

#[test]
fn a_row_and_its_button_are_two_controls() {
    let stage = Stage::new(300.);
    let menu = Cell::new(RowAction::Options);
    let draw = |ui: &mut Ui| {
        let row = ListRow {
            sign: Icon::Clock.into(),
            title: "Back up the notes",
            state: Some(("Paused", ui.visuals().text_color())),
            detail: "Daily at 9:00 AM",
            selected: false,
            action: menu.get(),
        };
        let shown = row.show(ui);
        let pressed = shown.button.as_ref().is_some_and(|button| button.clicked());
        (shown.row.clicked(), pressed)
    };
    let name = "Back up the notes, Paused, Daily at 9:00 AM";
    assert_eq!(stage.press(name, draw), (true, false));
    let options = "Options for Back up the notes";
    assert_eq!(stage.press(options, draw), (false, true));
    menu.set(RowAction::Add("Add to Tasks"));
    let add = "Add to Tasks · Back up the notes";
    assert_eq!(stage.press(add, draw), (false, true));
    menu.set(RowAction::Open);
    let plain = stage.show(draw);
    assert_eq!(plain.buttons().len(), 1);
    menu.set(RowAction::Text);
    let text = stage.show(draw);
    assert!(text.buttons().is_empty() && text.has(name));
}

#[test]
fn a_schedule_is_as_high_as_a_task() {
    let stage = Stage::new(238.);
    for title in [
        "Back up",
        "Read the notes of last week and send what is left to do",
    ] {
        let detail = "Work laptop";
        let task = stage.show(|ui| {
            let row = TaskRow {
                title,
                status: TaskStatus::Ready,
                detail: Some(detail),
                age: None,
                selected: false,
                owner: None,
                controls: TaskControls::Open,
            };
            let top = ui.cursor().top();
            row.show(ui, Density::Desktop);
            ui.cursor().top() - top
        });
        let row = stage.show(|ui| {
            let row = ListRow {
                sign: Icon::Clock.into(),
                title,
                state: None,
                detail,
                selected: false,
                action: RowAction::Open,
            };
            let top = ui.cursor().top();
            row.show(ui);
            ui.cursor().top() - top
        });
        assert_eq!(task.answer, row.answer, "{title}");
    }
}

#[test]
fn every_page_has_its_header_at_one_height() {
    // A wide, a middle and a narrow page.
    for width in [1100., 760., 560.] {
        let stage = Stage::new(width);
        let height = |add: &dyn Fn(&mut Ui)| {
            let shown = stage.show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let top = ui.cursor().top();
                add(ui);
                ui.cursor().top() - top
            });
            shown.answer
        };
        let meeting = |title: &str, alone| {
            height(&|ui| {
                let head = MeetingHead::<()> {
                    title,
                    detail: "Personal calendar · 45 min",
                    tint: Tint::Agent,
                    alone,
                    can_edit: true,
                    call: CallButton::Start,
                    choices: &[],
                };
                head.show(ui);
            })
        };
        for alone in [false, true] {
            let task = height(&|ui| {
                let bar = PageBar {
                    title: "Plan the team dinner",
                    alone,
                    lead: None,
                };
                bar.show(ui, |_, _| ());
            });
            let inbox = height(&|ui| {
                let header = InboxHeader {
                    service: Some(Service::Email),
                    title: "Work email",
                    status: "Codex · Work on this computer",
                    private: true,
                    paused: Some(false),
                    back: alone,
                };
                header.show(ui, Density::Desktop);
            });
            assert_eq!(inbox, task, "{width} {alone}");
            assert_eq!(meeting("Budget review", alone), task, "{width} {alone}");
        }
        let long = "The budget of the next year for the whole team ".repeat(4);
        let more = meeting(&long, false) - meeting("Budget review", false);
        assert!((18. ..22.).contains(&more), "a second line: {more}");
    }
}

/// Draws a page a few times, as the first frames settle the sizes.
fn paint(ctx: &Context, page: f32, mut draw: impl FnMut(&Context)) {
    for _ in 0..4 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(page, 700.))),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| draw(ctx));
    }
}

#[test]
fn inbox_and_meetings_have_one_list_width() {
    for page in [900., 1100., 1600.] {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        let mut widths = Vec::new();
        for meetings in [false, true, false] {
            paint(&ctx, page, |ctx| {
                let mut pane = match meetings {
                    true => ListPane::meetings(ctx, false),
                    false => ListPane::inbox(ctx, false),
                };
                // Short rows must not make the list narrower.
                pane.list(ctx, |ui| ui.label("A"));
                widths.push(pane.edge.expect("a list").width());
                pane.details(ctx, |_| ());
            });
        }
        let same = |width: &f32| (width - wide_list(page)).abs() < 0.5;
        assert!(widths.iter().all(same), "{page}: {widths:?}");
    }
}

#[test]
fn a_narrow_window_shows_the_list_or_the_details() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    for open in [ListPane::tasks, ListPane::inbox, ListPane::meetings] {
        for (page, reads) in [(560., false), (560., true), (1200., false), (1200., true)] {
            let narrow = page < 600.;
            paint(&ctx, page, |ctx| {
                let mut pane = open(ctx, reads);
                assert_eq!(pane.alone(), narrow);
                let list = pane.list(ctx, |_| ()).is_some();
                let details = pane.details(ctx, |_| ()).is_some();
                assert_eq!(list, !narrow || !reads, "{page} {reads}");
                assert_eq!(details, !narrow || reads, "{page} {reads}");
            });
        }
    }
}
