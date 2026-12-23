//! The small box that opens over any app, with made-up work.
use super::{Shot, Studio, blocks, theme};
use blocks::{
    FileTag, MenuItem, menu_divider,
    task_box::{
        Pick, PickMark, Reach, TaskField, context, outline, switch, tag, task_box, trouble,
    },
};
use eframe::egui::{self, Rect, pos2, vec2};
use togle_session::Provider;

const FOLDERS: [(&str, &str); 4] = [
    ("website", "C:\\Users\\Sample\\Projects\\website"),
    (
        "reports (in finance)",
        "C:\\Users\\Sample\\Documents\\finance\\reports",
    ),
    (
        "reports (in design)",
        "C:\\Users\\Sample\\Documents\\design\\reports",
    ),
    ("notes", "C:\\Users\\Sample\\notes"),
];

pub fn draw(studio: &Studio) {
    let shot = |name, height| Shot {
        name,
        size: [600., height],
        scale: 2.,
        phone: false,
    };
    studio.shot(shot("task-box-new", 160.), |ctx| page(ctx, Look::New));
    studio.shot(shot("task-box-existing", 160.), |ctx| {
        page(ctx, Look::Existing);
    });
    studio.shot(shot("task-box-full", 420.), |ctx| page(ctx, Look::Full));
    let agents = ["Agent: Claude Code · Personal"];
    studio.press(shot("task-box-agents", 420.), &agents, |ctx| {
        page(ctx, Look::New);
    });
    studio.press(
        shot("task-box-folders", 420.),
        &["Folder: website"],
        |ctx| {
            page(ctx, Look::New);
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    New,
    Existing,
    Full,
}

fn page(ctx: &egui::Context, look: Look) {
    let colors = theme::palette(&ctx.style().visuals);
    let mut reach = Reach::default();
    let frame = egui::Frame::new().fill(colors.stage);
    egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
        let (_, tall) = task_box(ui, |ui| parts(ui, look, &mut reach));
        let window = Rect::from_min_size(pos2(0., 0.), vec2(600., reach.height(tall)));
        outline(ui, window);
    });
}

fn parts(ui: &mut egui::Ui, look: Look, reach: &mut Reach) {
    if look == Look::Full {
        let device = Pick {
            name: "Device",
            text: "Build server",
            hint: "",
            mark: PickMark::Computer,
            arrow: true,
            paths: false,
        };
        device.show(ui, true, reach, |_| ());
    }
    let existing = look == Look::Existing;
    ui.horizontal(|ui| {
        let choices = [(true, "Existing task"), (false, "New task")];
        switch(ui, choices, existing, [true, true]);
        ui.add_space(2.);
        if existing {
            recipient(ui, reach);
        } else {
            agent(ui, reach);
            folder(ui, reach);
        }
    });
    let mut text = String::new();
    if look == Look::Full {
        tag(
            ui,
            "Write the release notes for version 2.4",
            "Use an automatic title",
        );
        tag(
            ui,
            "Call: Planning with the design team",
            "Leave the call out",
        );
        tag(ui, "Task · Release version 2.4", "Unlink task");
        context(ui, "Ask before commands and edits where supported.");
        ui.horizontal_wrapped(|ui| {
            for name in ["Screen capture.png", "release-plan.pdf"] {
                let file = FileTag {
                    name,
                    draft: true,
                    copy: false,
                };
                file.show(ui);
            }
        });
        text = "Read the plan and the call.\nThen write the notes in the same style as the last release.".into();
    }
    let field = TaskField {
        hint: "Say what to do, or hold F9 and say it",
        attaches: true,
        button: if existing { "Send" } else { "Start" },
        ready: look == Look::Full,
        busy: false,
        focus: false,
    };
    field.show(ui, &mut text);
    if look == Look::Full {
        trouble(ui, "Attach up to 8 files per message.");
    }
}

fn agent(ui: &mut egui::Ui, reach: &mut Reach) {
    let pick = Pick {
        name: "Agent",
        text: "Claude Code · Personal",
        hint: "",
        mark: PickMark::Agent(Provider::Claude),
        arrow: true,
        paths: false,
    };
    pick.show(ui, true, reach, |ui| {
        for (index, (name, note)) in [
            ("Claude Code · Personal", "Default account"),
            ("Claude Code · Work", ""),
            ("Codex · Personal", "Default account"),
        ]
        .into_iter()
        .enumerate()
        {
            MenuItem::new(name)
                .note(note)
                .checked(index == 0)
                .show(ui, true);
        }
        menu_divider(ui);
        MenuItem::new("+ Add Claude Code account").show(ui, true);
        MenuItem::new("+ Add Codex account").show(ui, true);
        MenuItem::new("Install Hermes").show(ui, true);
    });
}

fn folder(ui: &mut egui::Ui, reach: &mut Reach) {
    let pick = Pick {
        name: "Folder",
        text: "website",
        hint: FOLDERS[0].1,
        mark: PickMark::None,
        arrow: true,
        paths: true,
    };
    pick.show(ui, true, reach, |ui| {
        for (index, (name, path)) in FOLDERS.into_iter().enumerate() {
            MenuItem::new(name)
                .detail(path)
                .checked(index == 0)
                .show(ui, true);
        }
        menu_divider(ui);
        MenuItem::new("Choose…").show(ui, true);
    });
}

fn recipient(ui: &mut egui::Ui, reach: &mut Reach) {
    let pick = Pick {
        name: "Task",
        text: "Compare the two reports of the week and write down what changed",
        hint: "",
        mark: PickMark::Agent(Provider::Codex),
        arrow: true,
        paths: false,
    };
    pick.show(ui, true, reach, |_| ());
}
