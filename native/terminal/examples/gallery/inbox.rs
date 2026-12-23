//! The same people, words and times as docs/prototype/examples/inbox-*.png.
use super::super::{Shot, Studio, blocks, theme};
use blocks::inbox_rows::{Sections, UpdateRow, inbox_rule, section_label, source_row};
use blocks::{
    Density, InboxEditor, InboxHeader, InboxOptions, InboxOverview, InboxTopic, inbox_page,
    inbox_summary,
};
use chrono::TimeZone;
use eframe::egui::{self, Context, Frame, Margin, RichText, Ui};
use togle_session::{InboxDiscussion, InboxRole, InboxTurn, Service};

const ZONE: chrono_tz::Tz = chrono_tz::America::Chicago;

fn at(day: u32, hour: u32, minute: u32) -> i64 {
    ZONE.with_ymd_and_hms(2026, 12, day, hour, minute, 0)
        .unwrap()
        .timestamp()
}

fn turn(role: InboxRole, text: &str, at: i64) -> InboxTurn {
    InboxTurn {
        role,
        text: text.into(),
        at,
        run: None,
    }
}

fn thread(drafted: bool, waiting: bool) -> InboxDiscussion {
    let now = chrono::Utc::now().timestamp();
    let mut turns = vec![
        turn(
            InboxRole::Update,
            "Can the export ship on Friday?\nMaya needs an answer by 3 PM. I’d send Maya a quick update and wait for the date checks before promising Friday.",
            at(18, 9, 30),
        ),
        turn(InboxRole::Question, "Why did you flag this?", now),
        turn(
            InboxRole::Answer,
            "Maya needs to update the customer by 3 PM. The email asks for a release date, but it doesn’t confirm that the date checks passed.",
            now,
        ),
    ];
    if drafted {
        turns.push(turn(InboxRole::Question, "Draft reply", now));
        turns.push(turn(
            InboxRole::Draft,
            "Hi Maya, we’re aiming for Friday. I’ll confirm the release date as soon as the export date checks pass.",
            now,
        ));
    }
    InboxDiscussion {
        channel: "mail".into(),
        revision: "one".into(),
        turns,
        waiting,
        can_ask: true,
        task: Some(4),
        notice: None,
    }
}

const TOPIC: InboxTopic = InboxTopic {
    title: "Can the export ship on Friday?",
    sender: Some("Maya"),
    due: Some(
        "Can we ship the CSV export on Friday? I need to update the customer by 3 PM. Are the date checks done?",
    ),
    handled: false,
};

fn options(topic: Option<InboxTopic<'static>>, allow_task: bool) -> InboxOptions<'static> {
    InboxOptions {
        scope: "local",
        label: "Email · Work",
        service: Some(Service::Email),
        topic,
        allow_task,
        zone: Some(ZONE),
    }
}

fn agents(ui: &mut Ui, density: Density, selected: Option<usize>) {
    for (index, (name, service, count)) in [
        ("Email · Work", Service::Email, 2),
        ("Slack · Work", Service::Slack, 1),
        ("Jira · Work", Service::Jira, 1),
        ("Email · Personal", Service::Email, 1),
        ("Email · Support", Service::Email, 0),
        ("GitHub · Releases", Service::Github, 0),
    ]
    .into_iter()
    .enumerate()
    {
        ui.push_id(name, |ui| {
            source_row(
                ui,
                density,
                name,
                Some(service),
                count,
                selected == Some(index),
            )
        });
    }
}

fn updates(ui: &mut Ui, density: Density, selected: Option<usize>) {
    let mut sections = Sections::default();
    for (index, (source, title, when, urgent, handled)) in [
        (
            "Email · Work",
            "Maya needs a decision on Friday’s release by 3 PM.",
            at(18, 9, 30),
            true,
            false,
        ),
        (
            "Slack · Work",
            "Maya asked which time zone to use for exports.",
            at(18, 9, 15),
            false,
            false,
        ),
        (
            "Jira · Work",
            "EXP-42 still needs a check on the UTC fallback.",
            at(18, 9, 0),
            false,
            false,
        ),
        (
            "Email · Personal",
            "Sam needs the dinner head count by 6 PM.",
            at(17, 8, 30),
            false,
            false,
        ),
        (
            "Email · Work",
            "Leo asked you to review the sign-in copy.",
            at(17, 9, 30),
            false,
            true,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let time = sections.show(ui, handled, urgent, Some(when), Some(ZONE));
        let row = UpdateRow {
            source,
            title,
            handled,
            urgent,
            time: time.as_deref(),
        };
        ui.push_id(index, |ui| match density {
            Density::Desktop => row.desktop(ui, selected == Some(index)),
            Density::Touch => row.touch(ui, "Send Maya a quick update.", index < 3),
        });
    }
}

fn list(ctx: &Context, agent: Option<usize>, update: Option<usize>) {
    let colors = theme::palette(&ctx.style().visuals);
    let margin = Margin {
        left: 10,
        right: 10,
        top: 15,
        bottom: 0,
    };
    let panel = egui::SidePanel::left("list")
        .exact_width(340.)
        .show_separator_line(false)
        .frame(Frame::NONE.fill(colors.surface).inner_margin(margin))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(6.);
                ui.label(RichText::new("Inbox").font(theme::display(17.)));
            });
            ui.add_space(15.);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    section_label(ui, Density::Desktop, "Background agents");
                    agents(ui, Density::Desktop, agent);
                    ui.add_space(13.);
                    inbox_rule(ui);
                    ui.add_space(10.);
                    ui.spacing_mut().item_spacing.y = 2.;
                    updates(ui, Density::Desktop, update);
                });
        });
    let edge = panel.response.rect;
    ctx.layer_painter(panel.response.layer_id).line_segment(
        [edge.right_top(), edge.right_bottom()],
        egui::Stroke::new(1.0_f32, colors.line),
    );
}

fn page(ctx: &Context, contents: impl FnOnce(&mut Ui)) {
    let fill = theme::palette(&ctx.style().visuals).surface;
    egui::CentralPanel::default()
        .frame(Frame::NONE.fill(fill))
        .show(ctx, contents);
}

fn header(ui: &mut Ui, density: Density, status: &str, back: bool) {
    InboxHeader {
        service: Some(Service::Email),
        title: "Email · Work",
        status,
        private: true,
        paused: Some(false),
        back,
    }
    .show(ui, density);
}

pub fn draw(studio: &Studio) {
    let wide = |name| Shot {
        name,
        size: [1152., 735.],
        scale: 1.25,
        phone: false,
    };
    let phone = |name| Shot {
        name,
        size: [
            390.,
            if name == "inbox-phone-list" {
                900.
            } else {
                700.
            },
        ],
        scale: 2.,
        phone: true,
    };
    let mut editor = InboxEditor::default();
    studio.shot(wide("inbox-desktop"), |ctx| {
        list(ctx, None, Some(0));
        page(ctx, |ui| {
            header(ui, Density::Desktop, "Codex on Work laptop", false);
            let view = thread(true, false);
            editor.show(
                ui,
                Density::Desktop,
                &view,
                options(Some(TOPIC), true),
                |_| {},
            );
        });
    });
    let mut editor = InboxEditor::default();
    studio.shot(wide("inbox-open"), |ctx| {
        list(ctx, None, Some(0));
        page(ctx, |ui| {
            header(ui, Density::Desktop, "Codex on Work laptop", false);
            let view = thread(false, true);
            editor.show(
                ui,
                Density::Desktop,
                &view,
                options(Some(TOPIC), true),
                |_| {},
            );
        });
    });
    let mut editor = InboxEditor::default();
    studio.shot(wide("inbox-agent"), |ctx| {
        list(ctx, Some(0), None);
        page(ctx, |ui| {
            header(ui, Density::Desktop, "Codex on Work laptop", false);
            let mut view = thread(false, false);
            view.turns.truncate(1);
            view.can_ask = true;
            let overview = InboxOverview {
                service: Some(Service::Email),
                updates: &[
                    "Maya needs a decision on Friday’s release by 3 PM.",
                    "Leo asked you to review the sign-in copy.",
                ],
                reviewed: true,
                checking: false,
                problem: None,
            };
            editor.show(ui, Density::Desktop, &view, options(None, true), |ui| {
                overview.show(ui, Density::Desktop, |ui| {
                    ui.horizontal(|ui| {
                        let _ = ui.button("Run now");
                        let _ = ui.button("Pause checks");
                        ui.label("Checked");
                        let _ = ui.button("Open check");
                    });
                });
            });
        });
    });
    let mut editor = InboxEditor::default();
    studio.shot(
        Shot {
            name: "inbox-narrow",
            size: [420., 600.],
            scale: 1.5,
            phone: false,
        },
        |ctx| {
            page(ctx, |ui| {
                header(ui, Density::Desktop, "Codex on Work laptop", true);
                let view = thread(true, false);
                editor.show(
                    ui,
                    Density::Desktop,
                    &view,
                    options(Some(TOPIC), true),
                    |_| {},
                );
            });
        },
    );
    studio.shot(wide("inbox-summary"), |ctx| {
        list(ctx, None, Some(0));
        page(ctx, |ui| {
            InboxHeader {
                service: Some(Service::Email),
                title: "Email · Work",
                status: "Summary shared by Office server",
                private: false,
                paused: None,
                back: false,
            }
            .show(ui, Density::Desktop);
            inbox_page(ui, Density::Desktop, |ui| {
                let update = thread(false, false).turns.remove(0);
                inbox_summary(
                    ui,
                    Density::Desktop,
                    Some(Service::Email),
                    update,
                    Some(ZONE),
                );
                ui.add_space(16.);
                ui.weak("Private Inbox chat is off on Office server.");
            });
        });
    });
    let gutter = |ctx: &Context, contents: &mut dyn FnMut(&mut Ui)| {
        let fill = theme::palette(&ctx.style().visuals).surface;
        egui::CentralPanel::default()
            .frame(
                Frame::NONE
                    .fill(fill)
                    .inner_margin(Margin::symmetric(12, 10)),
            )
            .show(ctx, |ui| contents(ui));
    };
    studio.shot(phone("inbox-phone-list"), |ctx| {
        gutter(ctx, &mut |ui| {
            ui.label(RichText::new("Inbox").font(theme::display(32.)));
            ui.spacing_mut().item_spacing.y = 0.;
            ui.add_space(6.);
            section_label(ui, Density::Touch, "Background agents");
            agents(ui, Density::Touch, None);
            ui.add_space(12.);
            inbox_rule(ui);
            ui.add_space(6.);
            ui.spacing_mut().item_spacing.y = 2.;
            updates(ui, Density::Touch, None);
        });
    });
    let mut editor = InboxEditor::default();
    studio.shot(phone("inbox-phone-thread"), |ctx| {
        gutter(ctx, &mut |ui| {
            InboxHeader {
                service: Some(Service::Email),
                title: "Email · Work · Work laptop",
                status: "Can the export ship on Friday?",
                private: true,
                paused: None,
                back: true,
            }
            .show(ui, Density::Touch);
            let view = thread(false, false);
            editor.show(
                ui,
                Density::Touch,
                &view,
                options(Some(TOPIC), false),
                |_| {},
            );
        });
    });
}
