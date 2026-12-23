use super::*;
#[cfg(feature = "window")]
use egui::vec2;
use togle_session::{ProfileUsage, SessionCost};

fn report(provider: Provider, name: &str, tokens: Option<u64>) -> AgentUsage {
    AgentUsage {
        checked_at: 1_000,
        profiles: vec![ProfileUsage {
            provider,
            name: name.into(),
            weekly_tokens: tokens,
            partial: false,
            limits: vec![LimitWindow {
                used_percent: 82,
                duration_mins: Some(300),
                resets_at: Some(1_360),
            }],
            session_costs: vec![SessionCost {
                amount: 0.75,
                currency: "USD".into(),
            }],
        }],
        ..AgentUsage::default()
    }
}

#[test]
fn combine_only_recorded_tokens_and_never_merge_limits_or_money() {
    let mut local = report(Provider::Claude, "Team", Some(12_000));
    let server = report(Provider::Claude, "Team", Some(u64::MAX));
    let mut stale = report(Provider::Codex, "Team", Some(125));
    stale.unavailable = true;
    local.profiles[0].partial = true;
    let empty = report(Provider::Hermes, "Team", None);
    let readings = [&local, &server, &stale, &empty].map(|report| UsageSource {
        device: "id",
        name: "Same",
        reading: UsageReading::Report(report),
    });
    let combined = Combined::from_sources(&readings);
    assert_eq!(
        combined.profiles,
        BTreeMap::from([(Provider::Claude, 12_000 + u128::from(u64::MAX))])
    );
    assert!(combined.partial);
    assert_eq!(compact(9_999), "9,999");
    assert_eq!(compact(12_345), "12.3K");
    assert_eq!(compact(1_001_234), "1M");
    assert_eq!(exact(10_000_000_050), "10,000,000,050");
    assert_eq!(countdown(3601), "1h 1m");
    assert_eq!(countdown(86_401), "1d 0h");
}

#[cfg(feature = "window")]
#[test]
fn readings_wrap_in_a_narrow_sidebar_and_phone() {
    use egui::{CentralPanel, Context, Pos2, RawInput, Rect};
    let report = report(Provider::Codex, &"Long profile ".repeat(8), Some(u64::MAX));
    for (width, density) in [(170., Density::Desktop), (288., Density::Touch)] {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        crate::theme::apply(&ctx);
        let mut usage = UsagePanel {
            open: true,
            by_agent: true,
            ..Default::default()
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 2000.))),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let initial = ui.available_width();
                usage.heading(ui, density);
                let sources = [
                    UsageSource {
                        device: "c",
                        name: "This computer",
                        reading: UsageReading::Report(&report),
                    },
                    UsageSource {
                        device: "p",
                        name: "Private",
                        reading: UsageReading::Private,
                    },
                    UsageSource {
                        device: "d",
                        name: "Offline",
                        reading: UsageReading::Unavailable,
                    },
                ];
                assert!(usage.show(ui, density, &sources, 1_050).is_none());
                assert!(
                    ui.min_rect().width() <= initial + 1.,
                    "{} > {initial}",
                    ui.min_rect().width()
                );
            });
        });
    }
}
