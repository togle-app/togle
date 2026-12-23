use super::*;
use egui::{CentralPanel, Context, FullOutput, Pos2, RawInput, Shape, epaint::ClippedShape};
use line::{Form, parts};
use togle_session::{ContextUsage, ProfileUsage, SessionCost, Usage};

const HOUR: u64 = 3600;
const NOW: u64 = 1_000;

fn window(used_percent: u16, duration_mins: u32, left: u64) -> LimitWindow {
    LimitWindow {
        used_percent,
        duration_mins: Some(duration_mins),
        resets_at: Some(NOW + left),
    }
}

fn account(
    provider: Provider,
    name: &str,
    tokens: Option<u64>,
    limits: Vec<LimitWindow>,
) -> ProfileUsage {
    ProfileUsage {
        provider,
        name: name.into(),
        weekly_tokens: tokens,
        partial: false,
        limits,
        session_costs: vec![SessionCost {
            amount: 0.75,
            currency: "USD".into(),
        }],
    }
}

fn report(profiles: Vec<ProfileUsage>) -> AgentUsage {
    AgentUsage {
        checked_at: NOW as i64,
        profiles,
        ..AgentUsage::default()
    }
}

#[test]
fn combine_only_recorded_tokens_and_never_merge_limits_or_money() {
    let one = |provider, tokens| {
        let limits = vec![window(82, 300, 360)];
        report(vec![account(provider, "Team", tokens, limits)])
    };
    let mut local = one(Provider::Claude, Some(12_000));
    let server = one(Provider::Claude, Some(u64::MAX));
    let mut stale = one(Provider::Codex, Some(125));
    stale.unavailable = true;
    local.profiles[0].partial = true;
    let empty = one(Provider::Hermes, None);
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

#[test]
fn a_small_cost_is_not_rounded_to_nothing() {
    let shown = |amount| {
        let currency = "USD".into();
        money(&SessionCost { amount, currency })
    };
    assert_eq!(shown(0.0), "0.00 USD");
    assert_eq!(shown(0.00004), "<0.0001 USD");
    assert_eq!(shown(0.0034), "0.0034 USD");
    assert_eq!(shown(1.239), "1.24 USD");
}

/// Each limit as its row says it.
fn limits(profile: &ProfileUsage) -> Vec<String> {
    let reading = rows::Reading::of(Density::Desktop, profile, NOW);
    let limits = reading.limits.into_iter();
    limits
        .map(|limit| {
            let reset = limit.reset.unwrap_or_default();
            format!("{} {}% {reset}", limit.label, limit.used)
        })
        .collect()
}

#[test]
fn every_limit_says_its_length_and_when_it_starts_again() {
    let five = window(34, 300, 2 * HOUR + 600);
    let week = window(100, 10_080, 125 * HOUR);
    // A provider can report the week first.
    let mut both = account(
        Provider::Codex,
        "Team",
        None,
        vec![week.clone(), five.clone()],
    );
    let expected = ["5-hour 34% Resets in 2h 10m", "Weekly 100% Resets in 5d 5h"];
    assert_eq!(limits(&both), expected);
    both.limits.reverse();
    assert_eq!(limits(&both), expected);
    both.limits.remove(0);
    assert_eq!(limits(&both), expected[1..]);
    // It has started again since the reading.
    both.limits = vec![window(90, 300, 0), week];
    assert_eq!(limits(&both), expected[1..]);
    both.limits = vec![LimitWindow {
        used_percent: 7,
        duration_mins: None,
        resets_at: None,
    }];
    assert_eq!(limits(&both), ["Account limit 7% "]);
    assert_eq!(window_label(&five), "5-hour");
    assert_eq!(window_label(&window(1, 1_440, 1)), "Daily");
    assert_eq!(window_label(&window(1, 90, 1)), "90-minute");
}

#[test]
fn an_account_without_figures_says_so_once() {
    let read = |tokens, limits, partial| {
        let mut profile = account(Provider::Claude, "Team", tokens, limits);
        profile.partial = partial;
        profile.session_costs.clear();
        let reading = rows::Reading::of(Density::Desktop, &profile, NOW);
        let summary = reading.summary.first().cloned();
        (summary, reading.partial, reading.details.len())
    };
    let week = || vec![window(1, 10_080, HOUR)];
    let words = |text: &str| Some(text.to_owned());
    assert_eq!(
        read(None, Vec::new(), true),
        (words("Not reported"), false, 0)
    );
    assert_eq!(read(None, week(), true), (None, false, 0));
    assert_eq!(
        read(Some(950), week(), false),
        (words("950 tokens · 7d"), false, 0)
    );
    // The exact number, and why it can be too low.
    let long = read(Some(6_450_000_000), week(), true);
    assert_eq!(long, (words("6.45B tokens · 7d"), true, 2));
}

/// Words on the screen, their place, and whether they end with an ellipsis.
type Words = (String, Rect, bool);

fn words(output: &FullOutput) -> Vec<Words> {
    fn collect(shape: &Shape, words: &mut Vec<Words>) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, words)),
            Shape::Text(text) => {
                let place = Rect::from_min_size(text.pos, text.galley.size());
                words.push((text.galley.text().to_owned(), place, text.galley.elided));
            }
            _ => {}
        }
    }
    let mut words = Vec::new();
    for ClippedShape { shape, .. } in &output.shapes {
        collect(shape, &mut words);
    }
    words
}

/// Draws a part at the top left of a page this wide. Returns its height.
fn draw(width: f32, mut part: impl FnMut(&mut Ui)) -> (Vec<Words>, f32) {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let mut height = 0.;
    let mut shown = Vec::new();
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 3000.))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let top = ui.cursor().top();
                part(ui);
                height = ui.cursor().top() - top;
                let used = ui.min_rect().width();
                assert!(used <= width + 0.5, "{used} in {width}");
            });
        });
        shown = words(&output);
    }
    (shown, height)
}

fn many() -> AgentUsage {
    let long = "Long account name ".repeat(6);
    let both = || {
        vec![
            window(100, 300, 5 * HOUR - 1),
            window(100, 10_080, 167 * HOUR),
        ]
    };
    let mut accounts = vec![
        account(Provider::Codex, &long, Some(u64::MAX), both()),
        account(Provider::Claude, "Team", Some(666_000_000), both()),
        account(
            Provider::Claude,
            "Home",
            Some(12),
            vec![window(3, 10_080, HOUR)],
        ),
        account(Provider::Hermes, "", None, Vec::new()),
    ];
    accounts[0].partial = true;
    report(accounts)
}

fn section(report: &AgentUsage, panel: &mut UsagePanel, ui: &mut Ui) {
    let source = UsageSource {
        device: "local",
        name: "",
        reading: UsageReading::Report(report),
    };
    panel.section(ui, |panel, ui| panel.accounts(ui, &source, NOW));
}

#[test]
fn nothing_is_cut_off_or_under_the_scroll_bar_at_any_width() {
    let report = many();
    // From the narrowest sidebar of a small window to the widest.
    for width in [108., 124., 160., 190., 224., 260., 330., 528.] {
        let (shown, _) = draw(width, |ui| {
            let mut panel = UsagePanel {
                open: true,
                ..UsagePanel::default()
            };
            section(&report, &mut panel, ui);
        });
        let edge = side(Density::Desktop, width);
        for (text, place, elided) in &shown {
            assert!(
                place.left() >= edge && place.right() <= width - edge,
                "{text:?} at {place:?} in {width}"
            );
            assert!(!elided || text.contains("Long account"), "{text:?}");
            // At its narrowest, every other line still has room for its words.
            let lines = place.height() / 15.;
            assert!(
                lines < 1.5 || text.ends_with("Partial"),
                "{text:?} in {width}"
            );
        }
        for (index, (text, place, _)) in shown.iter().enumerate() {
            for (other, beside, _) in &shown[index + 1..] {
                let shared = place.intersect(*beside);
                let apart = shared.width() <= 0.5 || shared.height() <= 0.5;
                assert!(apart, "{text:?} and {other:?} in {width}");
            }
        }
        let resets = shown.iter().filter(|(text, ..)| text.contains("Resets in"));
        assert_eq!(resets.count(), 5, "{width}");
        let named = shown
            .iter()
            .find(|(text, ..)| text.contains("Long account"));
        assert!(named.unwrap().2, "a long name ends with an ellipsis");
    }
}

#[test]
fn the_accounts_are_inside_the_box_and_stay_while_the_host_counts() {
    let mut report = many();
    let mut draw = |open: bool, pending: bool| {
        report.pending = pending;
        draw(224., |ui| {
            let mut panel = UsagePanel {
                open,
                ..UsagePanel::default()
            };
            section(&report, &mut panel, ui);
        })
    };
    let (closed, low) = draw(false, false);
    assert_eq!(closed.len(), 1, "only the heading");
    let (still, high) = draw(true, false);
    assert!(low < 40. && high > 200.);
    // The next count says nothing and moves nothing.
    assert_eq!(draw(true, true), (still.clone(), high));
    assert!(still.iter().all(|(_, place, _)| place.bottom() < high));

    // Only a first count has nothing to show yet.
    report.profiles.clear();
    report.pending = true;
    let (first, _) = self::draw(224., |ui| {
        let mut panel = UsagePanel {
            open: true,
            ..UsagePanel::default()
        };
        section(&report, &mut panel, ui);
    });
    assert!(first.iter().any(|(text, ..)| text == "Reading usage…"));
}

#[test]
fn the_page_with_every_device_fits_a_narrow_sidebar() {
    let report = many();
    let reading = |device, name, reading| UsageSource {
        device,
        name,
        reading,
    };
    for width in [108., 170., 224., 420.] {
        let sources = [
            reading("c", "This computer", UsageReading::Report(&report)),
            reading("p", "Private", UsageReading::Private),
            reading("d", "Offline", UsageReading::Unavailable),
        ];
        let (shown, _) = draw(width, |ui| {
            let mut usage = UsagePanel {
                open: true,
                by_agent: true,
                ..Default::default()
            };
            assert!(usage.devices(ui, &sources, NOW).is_none());
        });
        for (text, place, _) in &shown {
            assert!(place.right() <= width, "{text:?} in {width}");
        }
        let has = |words: &str| shown.iter().any(|(text, ..)| text == words);
        assert!(has("Private") && has("This device isn’t sharing agent usage."));
        assert!(has("Couldn’t read usage from this device.") && has("Try again"));
    }
}

/// What a long conversation reports. The provider says the week first.
fn session() -> Usage {
    Usage {
        session_tokens: Some(405_123_456),
        context: Some(ContextUsage {
            used: 120_400,
            capacity: 1_000_000,
            cost: None,
        }),
        primary: Some(window(7, 10_080, 91 * HOUR)),
        secondary: Some(window(34, 300, 3 * HOUR + 720)),
        ..Usage::default()
    }
}

#[test]
fn the_line_over_a_terminal_leaves_out_the_least_important_words_first() {
    let line = |usage: &Usage, form| -> Vec<String> {
        let parts = parts(palette(&egui::Visuals::light()), usage, NOW, form);
        parts.into_iter().map(|part| part.words.text).collect()
    };
    assert_eq!(
        line(&Usage::default(), Form::Full),
        ["This session –", "Context –", "Account limits –"]
    );
    let mut usage = session();
    assert_eq!(
        line(&usage, Form::Full),
        [
            "This session 405M tokens",
            "Context 12% used · 120K of 1M tokens",
            "Account limits",
            "5-hour 34% used · resets in 3h 12m",
            "Weekly 7% used · resets in 3d 19h",
        ]
    );
    assert_eq!(
        line(&usage, Form::Brief)[1..],
        [
            "Context 12% used",
            "5-hour 34% used · resets in 3h 12m",
            "Weekly 7% used · resets in 3d 19h",
        ]
    );
    assert_eq!(
        line(&usage, Form::Numbers),
        ["Session 405M", "Context 12%", "5-hour 34%", "Weekly 7%"]
    );
    assert_eq!(line(&usage, Form::OneLimit), ["Context 12%", "5-hour 34%"]);
    assert_eq!(line(&usage, Form::Context), ["Context 12%"]);

    // Nobody says how much this model takes, and one limit started again.
    usage.context = Some(ContextUsage {
        used: 58_000,
        capacity: 0,
        cost: Some(SessionCost {
            amount: 1.239,
            currency: "USD".into(),
        }),
    });
    usage.secondary = Some(window(34, 300, 0));
    assert_eq!(
        line(&usage, Form::NoTimes)[1..],
        [
            "Context 58K tokens",
            "Reported session cost 1.24 USD",
            "Weekly 7% used"
        ]
    );
}

#[test]
fn the_line_over_a_terminal_is_one_line_at_every_width() {
    let known = session();
    let mut full = session();
    full.session_tokens = Some(u64::MAX);
    full.primary = Some(window(100, 10_080, 167 * HOUR));
    full.secondary = Some(window(100, 300, 5 * HOUR - 1));
    let mut height = None;
    for width in [90., 140., 200., 280., 360., 480., 640., 900., 1200., 1600.] {
        for usage in [&Usage::default(), &known, &full] {
            let (shown, high) = draw(width, |ui| {
                usage_line(ui, usage, NOW);
            });
            assert_eq!(high, *height.get_or_insert(high), "{width}");
            let has = |words: &str| shown.iter().any(|(text, ..)| text.starts_with(words));
            assert!(has("Context") && (width < 1200. || has("Account limits")));
            let mut left = 0.;
            for (text, place, elided) in shown {
                assert!(!elided && place.left() >= left, "{text:?} in {width}");
                assert!(place.right() <= width, "{text:?} in {width}");
                assert!(place.height() < 19., "{text:?} in {width}");
                left = place.right();
            }
        }
    }
}
