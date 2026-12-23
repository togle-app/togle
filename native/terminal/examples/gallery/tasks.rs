//! The Tasks list as desktop and phone draw it, with work on three devices.
use super::{Shot, Studio, blocks, theme};
use blocks::{Density, TaskControls, TaskDevices, TaskOwner, TaskRow, TaskStatus};
use eframe::egui;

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

pub fn draw(studio: &Studio) {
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
