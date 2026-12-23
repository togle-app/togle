//! The desktop's box with what agents used and the line over a terminal, with
//! invented accounts.
use super::super::{Shot, Studio, theme};
use eframe::egui::{CentralPanel, Context, Frame, Margin};
use std::cell::RefCell;
use togle_native_terminal::ui::{UsagePanel, UsageReading, UsageSource, usage_line};
use togle_session::{AgentUsage, ContextUsage, LimitWindow, ProfileUsage, Provider, Usage};

const NOW: u64 = 1_790_000_000;
const HOUR: u64 = 3600;

pub fn draw(studio: &Studio) {
    let window = |used_percent, duration_mins, left| LimitWindow {
        used_percent,
        duration_mins: Some(duration_mins),
        resets_at: Some(NOW + left),
    };
    let account = |provider, name: &str, tokens, limits| ProfileUsage {
        provider,
        name: name.into(),
        weekly_tokens: tokens,
        partial: name == "Studio",
        limits,
        session_costs: Vec::new(),
    };
    let report = AgentUsage {
        checked_at: 1,
        profiles: vec![
            account(
                Provider::Codex,
                "Work",
                Some(23_499_779),
                vec![window(1, 10_080, 125 * HOUR)],
            ),
            account(
                Provider::Codex,
                "Studio",
                Some(6_450_000_000),
                vec![window(100, 10_080, 52 * HOUR), window(12, 300, HOUR)],
            ),
            account(
                Provider::Claude,
                "A customer with a long name",
                Some(666_000_000),
                vec![
                    window(84, 300, 2 * HOUR + 600),
                    window(37, 10_080, 77 * HOUR),
                ],
            ),
            account(Provider::Claude, "Home", None, Vec::new()),
        ],
        ..Default::default()
    };
    for (name, width, presses) in [
        ("usage-box", 256., &["Agent usage", "Codex · Work"][..]),
        ("usage-box-closed", 256., &[][..]),
        ("usage-box-narrow", 140., &["Agent usage"][..]),
        ("usage-box-wide", 400., &["Agent usage"][..]),
    ] {
        let height = match presses {
            [] => 80.,
            _ if width < 200. => 640.,
            _ => 470.,
        };
        let shot = Shot {
            name,
            size: [width, height],
            scale: 2.,
            phone: false,
        };
        let state = RefCell::new((None, UsagePanel::default()));
        studio.press(shot, presses, |ctx| {
            let dark = ctx.style().visuals.dark_mode;
            let mut state = state.borrow_mut();
            if state.0 != Some(dark) {
                *state = (Some(dark), UsagePanel::default());
            }
            sidebar(ctx, &mut state.1, &report);
        });
    }

    let known = Usage {
        session_tokens: Some(405_123_456),
        context: Some(ContextUsage {
            used: 120_400,
            capacity: 1_000_000,
            cost: None,
        }),
        primary: Some(window(84, 300, 3 * HOUR + 720)),
        secondary: Some(window(37, 10_080, 91 * HOUR)),
        ..Default::default()
    };
    let shot = Shot {
        name: "usage-line",
        size: [1080., 270.],
        scale: 2.,
        phone: false,
    };
    studio.shot(shot, |ctx| {
        let fill = theme::palette(&ctx.style().visuals).surface;
        let frame = Frame::NONE.fill(fill).inner_margin(16);
        CentralPanel::default().frame(frame).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 11.;
            usage_line(ui, &Usage::default(), NOW);
            for width in [1048., 800., 600., 420., 280., 180., 90.] {
                ui.scope(|ui| {
                    ui.set_max_width(width);
                    usage_line(ui, &known, NOW);
                });
            }
        });
    });
}

fn sidebar(ctx: &Context, panel: &mut UsagePanel, report: &AgentUsage) {
    let fill = theme::palette(&ctx.style().visuals).surface;
    let frame = Frame::NONE
        .fill(fill)
        .inner_margin(Margin::symmetric(16, 18));
    CentralPanel::default().frame(frame).show(ctx, |ui| {
        let source = UsageSource {
            device: "local",
            name: "",
            reading: UsageReading::Report(report),
        };
        panel.section(ui, |panel, ui| panel.accounts(ui, &source, NOW));
    });
}
