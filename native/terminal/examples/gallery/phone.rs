//! The phone's own pages with invented sessions.
use super::super::{Shot, Studio, blocks, theme};
use blocks::{
    Density, Icon, QueuedReply, QueuedState, SessionStatus, ToolbarIcon, UsageReading,
    phone_page::{PageWidth, app_header, list_page, page_title, title_action},
    queued_replies,
    roster::{DeviceLink, Roster, RosterDevice, RosterRow, roster_summary},
};
use eframe::egui::{CentralPanel, ColorImage, Context, Frame, Id, TextureHandle, TextureOptions};
use std::cell::RefCell;
use togle_session::{AgentUsage, LimitWindow, ProfileUsage, Provider};

const NOW: u64 = 1_790_000_000_000;

pub fn draw(studio: &Studio) {
    let usage = AgentUsage {
        checked_at: 1,
        profiles: vec![ProfileUsage {
            provider: Provider::Claude,
            name: "Work".into(),
            weekly_tokens: Some(12_345_000),
            partial: false,
            limits: vec![
                LimitWindow {
                    used_percent: 82,
                    duration_mins: Some(300),
                    resets_at: Some(NOW / 1000 + 3600),
                },
                LimitWindow {
                    used_percent: 41,
                    duration_mins: Some(10_080),
                    resets_at: Some(NOW / 1000 + 125 * 3600),
                },
            ],
            session_costs: Vec::new(),
        }],
        ..Default::default()
    };
    for (name, width, height, presses) in [
        ("phone-agents", 360., 1180., &[][..]),
        ("phone-agents-usage", 412., 1500., &["Agent usage"][..]),
        ("phone-agents-priority", 412., 1240., &["By priority"][..]),
        ("phone-agents-tablet", 1000., 900., &[][..]),
    ] {
        let shot = Shot {
            name,
            size: [width, height],
            scale: if width > 600. { 1. } else { 2. },
            phone: true,
        };
        let state = RefCell::new((None, Roster::default()));
        studio.press(shot, presses, |ctx| {
            let dark = ctx.style().visuals.dark_mode;
            let mut state = state.borrow_mut();
            if state.0 != Some(dark) {
                *state = (Some(dark), Roster::default());
            }
            agents(ctx, &mut state.1, &devices(&usage));
        });
    }
}

fn logo(ctx: &Context) -> TextureHandle {
    let id = Id::new("logo");
    if let Some(logo) = ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
        return logo;
    }
    let png = include_bytes!("../../../../mobile/assets/togle.png");
    let png = image::load_from_memory(png).unwrap().into_rgba8();
    let size = [png.width() as usize, png.height() as usize];
    let picture = ColorImage::from_rgba_unmultiplied(size, png.as_raw());
    let logo = ctx.load_texture("logo", picture, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, logo.clone()));
    logo
}

fn agents(ctx: &Context, roster: &mut Roster, devices: &[RosterDevice<'_>]) {
    let fill = theme::palette(&ctx.style().visuals).bg;
    let panel = CentralPanel::default().frame(Frame::NONE.fill(fill));
    panel.show(ctx, |ui| {
        let logo = logo(ctx).id();
        app_header(ui, logo, "Togle Dev", Some("sam@example.com"));
        list_page(ui, "agents", PageWidth::Cards, |ui| {
            page_title(ui, "Agents", &roster_summary(devices), |ui| {
                title_action(ui, Icon::Plus, "Add device", true);
                ToolbarIcon::More.show(ui, Density::Touch, false, "Devices");
            });
            let replies = [
                QueuedReply {
                    text: "Then run the tests once more.",
                    quote: Some("The build passed."),
                    state: QueuedState::Waiting("Office laptop"),
                },
                QueuedReply {
                    text: "Stop after this step.",
                    quote: None,
                    state: QueuedState::Failed(
                        "The device is no longer accepting replies for this session.",
                    ),
                },
            ];
            queued_replies(ui, &replies, None);
            roster.show(ui, devices, "dev", NOW);
        });
    });
}

fn devices(usage: &AgentUsage) -> Vec<RosterDevice<'_>> {
    let row = |key, title, provider, folder, status, minutes: u64| RosterRow {
        key,
        title,
        account: None,
        provider: Some(provider),
        program: match provider {
            Provider::Claude => "Claude Code",
            Provider::Codex => "Codex",
            _ => "Hermes",
        },
        folder,
        elsewhere: false,
        updated: NOW - minutes * 60_000,
        status,
        says: None,
        chat: true,
        terminal: true,
        opening: false,
    };
    let device = |id, name, server, link, rows, usage| RosterDevice {
        id,
        name,
        server,
        link,
        rows,
        starts: link == DeviceLink::Online,
        usage,
        history: None,
    };
    let mut asks = row(
        "1",
        "Checkout with gift cards",
        Provider::Claude,
        "storefront",
        SessionStatus::Waiting,
        4,
    );
    asks.says = Some("Question for you".into());
    asks.account = Some("Work");
    let mut own = row(
        "3",
        "Release notes for the spring update of the store",
        Provider::Codex,
        "docs",
        SessionStatus::Working,
        12,
    );
    (own.elsewhere, own.terminal) = (true, false);
    vec![
        device(
            "vps",
            "Studio VPS",
            true,
            DeviceLink::Online,
            vec![
                asks,
                row(
                    "2",
                    "Nightly build",
                    Provider::Codex,
                    "storefront",
                    SessionStatus::Working,
                    1,
                ),
                own,
            ],
            UsageReading::Report(usage),
        ),
        device(
            "laptop",
            "Office laptop",
            false,
            DeviceLink::Offline,
            vec![row(
                "1",
                "Invoice export",
                Provider::Claude,
                "billing",
                SessionStatus::Offline,
                190,
            )],
            UsageReading::Offline,
        ),
        device(
            "old",
            "Old desktop",
            false,
            DeviceLink::Update,
            Vec::new(),
            UsageReading::Unavailable,
        ),
    ]
}
