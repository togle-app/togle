//! Agents of the desktop with invented names: their marks, the rows of
//! Settings and the list to pick another agent from.
use super::super::{Shot, Studio, blocks, theme};
use blocks::{
    AgentChoice, AgentLine, AgentMark, Density, SessionRow, SessionStatus, agent_button,
    page::{Field, SmallStyle, Words, small_button},
};
use eframe::egui::{CentralPanel, Frame, Margin, Sense, vec2};
use togle_session::Provider;

const DESK: Density = Density::Desktop;
const NAMES: [(&str, &str); 12] = [
    ("term-gemini-cli", "Gemini CLI"),
    ("term-goose", "goose"),
    ("term-opencode", "OpenCode"),
    ("term-github-copilot", "GitHub Copilot"),
    ("term-qwen-code", "Qwen Code"),
    ("term-cursor", "Cursor"),
    ("term-aider", "Aider"),
    ("term-grok", "Grok"),
    ("term-amp", "Amp"),
    ("term-kiro", "Kiro"),
    ("term-junie", "Junie"),
    ("term-mine", "Mine"),
];

pub fn draw(studio: &Studio) {
    let shot = |name, height| Shot {
        name,
        size: [460., height],
        scale: 2.,
        phone: false,
    };
    studio.shot(shot("agent-rows", 620.), |ctx| {
        let colors = theme::palette(&ctx.style().visuals);
        CentralPanel::default()
            .frame(Frame::NONE.fill(colors.bg).inner_margin(Margin::same(14)))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (id, name) in NAMES {
                        let (place, _) = ui.allocate_exact_size(vec2(20., 20.), Sense::hover());
                        AgentMark::of(id, name).paint(ui, place, colors.ink);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    agent_button(ui, DESK, Provider::Claude.into(), false, "Claude Code");
                    for (id, name) in &NAMES[5..8] {
                        let mark = AgentMark::of(id, name);
                        agent_button(ui, DESK, mark, *name == "Aider", name);
                    }
                    let mine = AgentMark::of("term-mine", "Mine");
                    agent_button(ui, DESK, mine, false, "Mine · Not found");
                });
                ui.add_space(10.);
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    let account = ["Sign in", "Remove"].map(|word| (word, word.to_owned()));
                    let added = ["Edit", "Remove"].map(|word| (word, word.to_owned()));
                    type Row<'a> = (AgentMark, &'a str, bool, &'a str, &'a [(&'a str, String)]);
                    let rows: [Row<'_>; 5] = [
                        (
                            Provider::Claude.into(),
                            "Claude Code · Company",
                            true,
                            "Sign-in detected",
                            &account,
                        ),
                        (
                            Provider::Codex.into(),
                            "Codex",
                            true,
                            "Signed out",
                            &account,
                        ),
                        (
                            Provider::Claude.into(),
                            "Claude Code · A customer with a long name",
                            true,
                            "Verified sign-in",
                            &account,
                        ),
                        (
                            AgentMark::of("term-grok", "Grok"),
                            "Grok",
                            false,
                            "Found",
                            &added[1..],
                        ),
                        (
                            AgentMark::of("term-mine", "Mine"),
                            "Mine",
                            false,
                            "",
                            &added,
                        ),
                    ];
                    for (index, (mark, name, rename, state, actions)) in
                        rows.into_iter().enumerate()
                    {
                        ui.push_id(index, |ui| {
                            AgentLine {
                                mark,
                                name,
                                rename: rename.then_some("Rename account"),
                                state,
                                actions,
                                enabled: true,
                            }
                            .show(ui);
                        });
                    }
                });
                ui.add_space(10.);
                for (index, (id, name)) in NAMES[..2].iter().enumerate() {
                    let row = SessionRow {
                        button: false,
                        elsewhere: false,
                        title: "Fix the sign-in page",
                        subtitle: name,
                        mark: Some(AgentMark::of(id, name)),
                        profile: None,
                        status: [SessionStatus::Working, SessionStatus::Stopped][index],
                        updated: 60_000,
                    };
                    ui.push_id(("row", index), |ui| {
                        row.show(ui, DESK, false, 200_000, name)
                    });
                }
                let mine = SessionRow {
                    button: false,
                    elsewhere: false,
                    title: "Mine",
                    subtitle: "",
                    mark: Some(AgentMark::of("term-mine", "Mine")),
                    profile: None,
                    status: SessionStatus::Working,
                    updated: 60_000,
                };
                mine.show(ui, DESK, true, 200_000, "Mine");
            });
    });
    studio.shot(shot("agent-choices", 330.), |ctx| {
        let fill = theme::palette(&ctx.style().visuals).surface;
        CentralPanel::default()
            .frame(Frame::NONE.fill(fill).inner_margin(Margin::same(18)))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 12.;
                Words::Title.show(ui, DESK, "Add another agent");
                let mut query = String::new();
                Field::line("Search", "Name or what it does", 80).show(ui, DESK, &mut query);
                blocks::page::section(ui, DESK, "Found on this computer", None);
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.;
                    for (id, name, description) in [
                        ("term-goose", "goose", "A local, extensible, open source AI agent"),
                        (
                            "term-aider",
                            "Aider",
                            "AI pair programming in your terminal, with a line that is too long for this row",
                        ),
                    ] {
                        AgentChoice {
                            mark: AgentMark::of(id, name),
                            name,
                            description,
                            action: "Add",
                            hint: "Starts with: goose session",
                            enabled: true,
                        }
                        .show(ui);
                    }
                });
                small_button(ui, DESK, "Close", SmallStyle::Plain, true);
            });
    });
}
