//! The Geni panel and the phone's Geni page with invented agents and words.
use super::super::{Shot, Studio, blocks, theme};
use blocks::assistant::{
    self, AvailableCommands, Computer, Conversation, Header, Menu, Notice, PageHeader, Place,
    Skills, computers, notice_list, transcript,
};
use blocks::{Density, GeniMark, MessageComposer};
use eframe::egui::{self, Context, Frame, Id, Margin, TopBottomPanel, Ui};

const ANSWER: &str = "Two agents need you before the **1.8 release**.\n\n### Waiting now\n\n1. *Invoice import* asks whether to run the migration on `staging`.\n2. *Pricing page* finished and wants a review.\n\n| Check | Result |\n| :--- | :---: |\n| Date export | Passed |\n| Mobile layout | 2 warnings |\n\n```sh\nnpm run test:dates -- --watch=false\n```\n\n> The release note still says Friday.\n\n- [x] Changelog\n- [ ] Customer email\n\nOpen the [release checklist](https://example.com/release) for the rest.";

fn talk() -> Conversation {
    let mut talk = Conversation::default();
    talk.answered(
        "What’s blocking the release?".into(),
        ANSWER.into(),
        Some("GPT-5.6 Sol · Work".into()),
    );
    talk
}

fn waiting() -> Vec<(u64, Notice)> {
    vec![
        (
            1,
            Notice::waiting("Claude Code", "Invoice import · Studio PC".into(), true),
        ),
        (
            2,
            Notice::waiting(
                "Codex",
                "Pricing page on small screens · TSOL".into(),
                false,
            ),
        ),
    ]
}

const COMMANDS: AvailableCommands = AvailableCommands {
    goals: true,
    models: true,
    settings: true,
    memory: true,
    checks: true,
};

#[derive(Default)]
struct Scene {
    talk: Conversation,
    draft: String,
    notices: bool,
    problem: Option<&'static str>,
    pending: Option<&'static str>,
}

impl Scene {
    fn panel(&mut self, ctx: &Context) {
        let colors = theme::palette(&ctx.style().visuals);
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(colors.surface))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                Header {
                    mark: GeniMark::Online { turning: true },
                    name: "Geni",
                    host: "Studio PC",
                    model: Some("GPT-5.6 Sol · Work"),
                }
                .show(ui);
                let margin = Margin {
                    left: 14,
                    right: 14,
                    top: 0,
                    bottom: 14,
                };
                self.below(ui, Density::Desktop, margin);
            });
    }

    fn phone(&mut self, ctx: &Context) {
        let colors = theme::palette(&ctx.style().visuals);
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(colors.surface))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let place = Place::Host {
                    name: "Studio PC",
                    server: false,
                    verified: true,
                    model: Some("GPT-5.6 Sol · Work"),
                    enabled: true,
                };
                heading(ui, place);
                if let Some(text) = self.problem {
                    assistant::flash(ui, Density::Touch, Id::new("problem"), text, true);
                }
                let side = assistant::sides(ui, Density::Touch)[1] as i8;
                let margin = Margin {
                    left: side,
                    right: side,
                    top: if Skills::completes(&self.draft) { 0 } else { 8 },
                    bottom: 14,
                };
                self.below(ui, Density::Touch, margin);
            });
    }

    fn below(&mut self, ui: &mut Ui, density: Density, margin: Margin) {
        let editor = Id::new("editor");
        let shortcuts = Skills::completes(&self.draft);
        let response = TopBottomPanel::bottom("entry")
            .frame(Frame::NONE.inner_margin(margin))
            .show_separator_line(false)
            .default_height(62.)
            .min_height(0.)
            .show_inside(ui, |ui| {
                MessageComposer::Assistant {
                    name: "Geni",
                    shortcuts,
                    responding: self.pending.is_some(),
                    available: true,
                }
                .show(ui, density, editor, &mut self.draft)
            })
            .inner;
        if shortcuts {
            let mut skills = Skills::default();
            skills.configure(true);
            let menu = Menu {
                density,
                editor,
                name: "Geni",
                commands: COMMANDS,
            };
            menu.show(ui, &mut skills, &mut self.draft, response.rect);
        }
        if let Some(text) = self.problem.filter(|_| density == Density::Desktop) {
            assistant::flash(ui, density, Id::new("problem"), text, true);
        }
        let rows = if self.notices { waiting() } else { Vec::new() };
        notice_list(ui, density, Id::new("waiting"), true, &rows);
        transcript(ui, density, Id::new("history"), |ui, asked| {
            if self.talk.is_empty() && self.pending.is_none() {
                assistant::greeting(ui, density, rows.len(), None);
            }
            self.talk.show(ui, density, "Geni", asked);
            if let Some(text) = self.pending {
                asked.push((assistant::question(ui, density, text), text));
                assistant::working(ui, density);
            }
        });
    }
}

fn heading(ui: &mut Ui, place: Place<'_>) {
    let side = assistant::sides(ui, Density::Touch)[0] as i8;
    Frame::NONE
        .inner_margin(Margin::symmetric(side, 0))
        .show(ui, |ui| {
            PageHeader {
                name: "Geni",
                place,
            }
            .show(ui)
        });
}

/// The list of computers on the phone.
fn hosts(ctx: &Context) {
    let colors = theme::palette(&ctx.style().visuals);
    egui::CentralPanel::default()
        .frame(Frame::NONE.fill(colors.surface))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let text = "Choose a computer";
            heading(ui, Place::Status { text, online: true });
            Frame::NONE
                .inner_margin(Margin::symmetric(18, 12))
                .show(ui, |ui| {
                    let row = |name, server, detail, selected, enabled| Computer {
                        name,
                        server,
                        detail,
                        selected,
                        enabled,
                    };
                    let rows = [
                        row("Studio PC", false, "Available", true, true),
                        row(
                            "Shared build server in the London office",
                            true,
                            "Needs an AI account",
                            false,
                            true,
                        ),
                        row("Old laptop", false, "Offline or unavailable", false, false),
                    ];
                    computers(ui, &rows);
                });
        });
}

fn shot(studio: &Studio, name: &'static str, phone: bool, mut scene: Scene) {
    let size = if phone { [390., 700.] } else { [388., 720.] };
    studio.shot(
        Shot {
            name,
            size,
            scale: 2.,
            phone,
        },
        |ctx| {
            if phone {
                scene.phone(ctx);
            } else {
                scene.panel(ctx);
            }
        },
    );
}

pub fn draw(studio: &Studio) {
    let list = Shot {
        name: "geni-phone-hosts",
        size: [390., 420.],
        scale: 2.,
        phone: true,
    };
    studio.shot(list, hosts);
    for (phone, [answer, empty, menu, asking]) in [
        (
            false,
            [
                "geni-desktop-answer",
                "geni-desktop-empty",
                "geni-desktop-menu",
                "geni-desktop-asking",
            ],
        ),
        (
            true,
            [
                "geni-phone-answer",
                "geni-phone-empty",
                "geni-phone-menu",
                "geni-phone-asking",
            ],
        ),
    ] {
        shot(
            studio,
            answer,
            phone,
            Scene {
                talk: talk(),
                ..Default::default()
            },
        );
        shot(
            studio,
            empty,
            phone,
            Scene {
                notices: true,
                ..Default::default()
            },
        );
        shot(
            studio,
            menu,
            phone,
            Scene {
                talk: talk(),
                draft: "/".into(),
                ..Default::default()
            },
        );
        shot(
            studio,
            asking,
            phone,
            Scene {
                notices: true,
                pending: Some("Ask Invoice import to use staging, then tell me when it’s done."),
                problem: Some("Could not read agent notices."),
                draft: "Also check whether the customer email mentions the new date, and draft a short reply for Maya that I can review first.".into(),
                ..Default::default()
            },
        );
    }
}
