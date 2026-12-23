//! The Tasks list as desktop and phone draw it, with work on three devices.
//! `tasks-tabs` shows its three tabs side by side: their parts must line up.
use super::{Shot, Studio, blocks, theme};
use blocks::{
    Density, Icon, TaskControls, TaskDevices, TaskOwner, TaskRow, TaskStatus,
    task_list::{ListHeader, ListRow, ListSearch, RowAction, Sign, list_button},
};
use eframe::egui;
use togle_session::Service;

const LAPTOP: TaskOwner = TaskOwner::Paired {
    id: "a",
    name: "Studio Laptop with a rather long name for a sidebar",
    server: false,
};
const SERVER: TaskOwner = TaskOwner::Paired {
    id: "b",
    name: "Build server",
    server: true,
};

/// The space that the pages give every list.
const MARGIN: egui::Margin = egui::Margin {
    left: 9,
    right: 9,
    top: 16,
    bottom: 0,
};
const TABS: [(usize, &str); 3] = [(0, "All"), (1, "Suggested"), (2, "Scheduled")];

fn tabs(studio: &Studio) {
    let shot = Shot {
        name: "tasks-tabs",
        size: [876., 520.],
        scale: 2.,
        phone: false,
    };
    studio.shot(shot, |ctx| {
        let colors = theme::palette(&ctx.style().visuals);
        for (tab, side) in ["left", "middle"].into_iter().enumerate() {
            let frame = egui::Frame::NONE.fill(colors.surface).inner_margin(MARGIN);
            egui::SidePanel::left(side)
                .exact_width(292.)
                .frame(frame)
                .show(ctx, |ui| pane(ui, tab));
        }
        let frame = egui::Frame::NONE.fill(colors.surface).inner_margin(MARGIN);
        egui::CentralPanel::default()
            .frame(frame)
            .show(ctx, |ui| pane(ui, 2));
    });
}

fn pane(ui: &mut egui::Ui, tab: usize) {
    let header = ListHeader {
        title: "Tasks",
        tabs: &TABS,
        selected: tab,
        things: ["tasks", "suggestions", "schedules"][tab],
        tags: &[],
    };
    header.show(ui, &mut ListSearch::default(), |ui| {
        if tab == 2 {
            list_button(ui, "Schedule a task", true);
        } else {
            let (id, mut draft) = (ui.id().with("draft"), String::new());
            let density = Density::Desktop;
            blocks::task_composer(ui, density, id, &mut draft, false, 200);
        }
    });
    ui.spacing_mut().item_spacing.y = 2.;
    let row = |ui: &mut egui::Ui, sign: Sign, words: [&str; 2], at: usize, action| {
        ListRow {
            sign,
            title: words[0],
            state: None,
            detail: words[1],
            selected: at == 1,
            action,
        }
        .show(ui);
    };
    let heading = |ui: &mut egui::Ui, name: &str, count: usize| {
        blocks::task_group_heading(ui, Density::Desktop, name, count, true);
    };
    match tab {
        0 => {
            heading(ui, "Important", 2);
            for (index, status) in [TaskStatus::Working, TaskStatus::Ready]
                .into_iter()
                .enumerate()
            {
                TaskRow {
                    title: ["Check the nightly import", "Send the menu photos to print"][index],
                    detail: Some(["orders", "website"][index]),
                    status,
                    age: Some("4m"),
                    selected: index == 1,
                    owner: None,
                    controls: TaskControls::Open,
                }
                .show(ui, Density::Desktop);
            }
        }
        1 => {
            heading(ui, "Weekly planning", 2);
            let add = RowAction::Add("Add to Tasks");
            let sign = Icon::Sparkle.into();
            row(ui, sign, ["Send the new dates", "Yesterday"], 0, add);
            row(ui, sign, ["Ask for a second quote", "Yesterday"], 1, add);
        }
        _ => {
            heading(ui, "Schedules", 1);
            let options = RowAction::Options;
            let brief = ["Morning brief", "Daily at 8:21 AM"];
            row(ui, Icon::Clock.into(), brief, 0, options);
            heading(ui, "Background agents", 1);
            let email = ["Work email", "Weekdays at 9:30 AM"];
            row(ui, Sign::Service(Service::Email), email, 1, options);
        }
    }
}

pub fn draw(studio: &Studio) {
    tabs(studio);
    for (name, size, phone) in [
        ("tasks-desktop", [292., 560.], false),
        ("tasks-phone", [360., 640.], true),
        ("tasks-phone-small", [320., 640.], true),
    ] {
        studio.shot(
            Shot {
                name,
                size,
                scale: 2.,
                phone,
            },
            |ctx| {
                let density = if phone {
                    Density::Touch
                } else {
                    Density::Desktop
                };
                let colors = theme::palette(&ctx.style().visuals);
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(if phone { colors.bg } else { colors.surface })
                            .inner_margin(if phone { 12 } else { 10 }),
                    )
                    .show(ctx, |ui| list(ui, density, phone));
            },
        );
    }
}

fn list(ui: &mut egui::Ui, density: Density, phone: bool) {
    let here = if phone {
        TaskOwner::ThisPhone
    } else {
        TaskOwner::ThisComputer
    };
    ui.spacing_mut().item_spacing.y = if phone { 0. } else { 2. };
    blocks::task_group_heading(ui, density, "Important", 6, true);
    let mut devices = TaskDevices::new(true);
    for (index, (owner, title, detail, status, age)) in [
        (
            here,
            "Send the menu photos to print",
            None,
            TaskStatus::Open,
            None,
        ),
        (
            here,
            "Plan the release",
            None,
            TaskStatus::NeedsInput,
            Some("4m"),
        ),
        (here, "Call the printer", None, TaskStatus::Resolved, None),
        (
            SERVER,
            "Check the nightly import",
            Some("orders"),
            TaskStatus::Working,
            Some("now"),
        ),
        (
            LAPTOP,
            "Fix the delivery map on small phones and tablets",
            Some("website"),
            TaskStatus::Ready,
            Some("2h"),
        ),
        (
            LAPTOP,
            "Rename the catering forms",
            None,
            TaskStatus::Open,
            Some("3d"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        devices.heading(ui, density, owner);
        TaskRow {
            title,
            detail,
            status,
            age,
            selected: index == 1 && !phone,
            owner: Some(owner),
            controls: match owner {
                TaskOwner::ThisPhone if index == 1 => TaskControls::Options,
                TaskOwner::ThisPhone => TaskControls::Check,
                _ => TaskControls::Open,
            },
        }
        .show(ui, density);
    }
    ui.add_space(8.);
    blocks::task_group_heading(ui, density, "Resolved", 3, false);
}
