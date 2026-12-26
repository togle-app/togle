//! The last output of a shell as a draft, and a server that found its port
//! taken.
use super::{Studio, beside, desk, sized};
use eframe::egui::{self, Pos2, pos2};
use togle_native_terminal::{
    pages::shell::{Draft, Port, PortOffer, ask, show_draft, show_port},
    theme::palette,
    ui::AgentMark,
    view,
};
use togle_session::{Provider, shell::Output};

fn lines(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines().map(str::to_owned)
}

pub fn draw(studio: &Studio) {
    let output = Output::new(Some("pwd"), lines("D:\\Projects\\storefront"), false);
    let failed = "> storefront@1.0.0 test\n> vitest run\n\n FAIL  src/reports/export.test.ts\n   ✕ keeps the day of the report (4 ms)\n\nAssertionError: expected '2026-12-24' to be '2026-12-25'\n\n Test Files  1 failed | 17 passed (18)";
    let long = Output::new(Some("npm test"), lines(failed), true);
    for (shot, output, waits, refused) in [
        (desk("desk-ask-output"), &output, false, None),
        (desk("desk-ask-long"), &long, true, None),
        (
            sized("narrow-ask-output", [390., 844.]),
            &long,
            false,
            Some("Codex waits for an answer. Give it first."),
        ),
    ] {
        let mut text = output.draft("", "Terminal 2");
        studio.shot(shot, |ctx| {
            show_draft(
                ctx,
                Draft {
                    number: 1,
                    agent: "Codex",
                    text: &mut text,
                    cut: output.cut,
                    pictures: 0,
                    quote: None,
                    waits,
                    problem: None,
                    refused,
                    keeps: true,
                },
            );
        });
    }
    let command = PortOffer::Command {
        port: 3001,
        command: "npm.cmd run dev -- --port 3001",
        busy: false,
    };
    let page = |offer, holder, go, problem| Port {
        port: 3000,
        computer: "My computer",
        holder,
        offer,
        go,
        problem,
    };
    for (shot, offers) in [
        (desk("desk-port-help"), 5),
        (sized("narrow-port-help", [390., 844.]), 5),
    ] {
        let room = if shot.size[0] < 740. {
            egui::Rect::from_min_size(Pos2::ZERO, shot.size.into())
        } else {
            beside(shot.size)
        };
        let pages = [
            page(command, "Terminal 2 uses it.", Some("Terminal 2"), None),
            page(
                PortOffer::Unknown { free: Some(3001) },
                "node.exe uses it, outside Togle.",
                None,
                None,
            ),
            page(PortOffer::Full, "Another program uses it.", None, None),
            page(PortOffer::Typed { port: 3001 }, "", None, None),
            page(
                command,
                "This terminal still uses it.",
                None,
                Some(
                    "You have typed at this prompt. Press Ctrl+C there, then choose the port again.",
                ),
            ),
        ];
        studio.shot(shot, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = palette(ui.visuals());
                ui.painter().rect_filled(room, 0, p.bg);
                let mut place = room.shrink(12.);
                for (at, page) in pages.iter().take(offers).enumerate() {
                    ui.push_id(at, |ui| show_port(ui, place, 0., page));
                    place.min.y += 150.;
                }
                let mark = Some(AgentMark::from(Provider::Codex));
                let foot = view::lay(ui, ask(p, "Codex", mark), None, None);
                foot.show(ui, pos2(room.right() - 120., room.bottom() - 26.));
            });
        });
    }
}
