//! What a session tells about itself, below its name in the sheet that the
//! three dots open.
use crate::{
    theme::{Palette, palette, semibold},
    ui::{
        Icon,
        activity::local_time,
        lines::{Passage, format, paragraph},
        usage::{countdown, window_label},
    },
};
use egui::{FontId, Rect, Ui, Vec2, pos2, text::LayoutJob, vec2};
use std::borrow::Cow;
use togle_session::{AgentUsage, LimitWindow, Provider};

/// A limit of the account that the agent works with.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountLimit<'a> {
    pub label: Cow<'a, str>,
    pub used: f64,
    /// In milliseconds.
    pub resets_at: Option<u64>,
}

impl AccountLimit<'_> {
    /// The limits of the account called `name`, as its computer reads them.
    pub fn of(usage: &AgentUsage, provider: Provider, name: Option<&str>) -> Vec<Self> {
        let profiles = || {
            let profiles = usage.profiles.iter();
            profiles.filter(move |profile| profile.provider == provider)
        };
        let named = profiles().find(|profile| Some(profile.name.as_str()) == name);
        // Without a name for it, only one account can be meant.
        let only = profiles().next().filter(|_| profiles().count() == 1);
        let limits = named.or(only).map(|profile| profile.limits.as_slice());
        let limit = |window: &LimitWindow| Self {
            label: window_label(window).into(),
            used: window.used_percent.into(),
            resets_at: window.resets_at.map(|at| at.saturating_mul(1000)),
        };
        limits.unwrap_or_default().iter().map(limit).collect()
    }
}

/// What a session used, as far as its computer says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionReadings<'a> {
    pub session: &'a [String],
    pub limits: Vec<AccountLimit<'a>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionFacts<'a> {
    pub model: Option<&'a str>,
    pub updated: Option<u64>,
    /// Why nothing new comes from its computer.
    pub away: Option<&'a str>,
    /// Nothing before this phone read the session.
    pub usage: Option<SessionReadings<'a>>,
}

/// "Updated Dec 23, 2026, 06:30". Nothing for a time that can't be right.
fn updated(at: u64) -> Option<String> {
    let at = local_time(Some(at))?;
    Some(at.format("Updated %b %-d, %Y, %H:%M").to_string())
}

impl SessionFacts<'_> {
    pub fn show(&self, ui: &mut Ui, now: u64) {
        let colors = palette(ui.visuals());
        let meta = |ui: &mut Ui, text: &str| {
            paragraph(ui, text, FontId::proportional(12.), colors.muted, 17.);
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            if let Some(model) = self.model {
                meta(ui, model);
            }
            if let Some(updated) = self.updated.and_then(updated) {
                meta(ui, &updated);
            }
            if let Some(away) = self.away {
                ui.add_space(6.);
                meta(ui, away);
            }
            if let Some(usage) = &self.usage {
                ui.add_space(5.);
                let mut readings: Vec<_> = usage.session.iter().map(|line| plain(line)).collect();
                if readings.is_empty() {
                    readings.push(plain("Not reported"));
                }
                rows(ui, colors, Icon::Usage, "This session", readings);
                if !usage.limits.is_empty() {
                    ui.add_space(3.);
                    let limits = usage.limits.iter().map(|limit| limit.words(colors, now));
                    rows(ui, colors, Icon::Clock, "Account limits", limits.collect());
                }
            }
        });
    }
}

fn plain(text: &str) -> LayoutJob {
    // The painter gives it the color of quiet words.
    let color = egui::Color32::PLACEHOLDER;
    LayoutJob::single_section(
        text.to_owned(),
        format(FontId::proportional(12.), color, 17.),
    )
}

impl AccountLimit<'_> {
    fn words(&self, colors: &Palette, now: u64) -> LayoutJob {
        let mut words = plain(&format!("{} ", self.label));
        let used = (self.used * 10.).round() / 10.;
        let strong = format(semibold(12.), colors.ink, 17.);
        words.append(&format!("{used}% used"), 0., strong);
        if let Some(at) = self.resets_at {
            let left = at.saturating_sub(now).div_ceil(1000);
            let words_left = if left == 0 {
                " · reset due".to_owned()
            } else {
                format!(" · resets in {}", countdown(left))
            };
            let quiet = format(FontId::proportional(12.), egui::Color32::PLACEHOLDER, 17.);
            words.append(&words_left, 0., quiet);
        }
        words
    }
}

/// A caption with its readings beside it. All captions have the same room.
fn rows(ui: &mut Ui, colors: &Palette, icon: Icon, caption: &str, lines: Vec<LayoutJob>) {
    const CAPTION: f32 = 104.;
    const BEFORE: f32 = 14. + 5.;
    let width = ui.available_width();
    let caption = Passage::new(
        ui,
        caption,
        semibold(12.),
        colors.muted,
        16.,
        CAPTION - BEFORE,
    );
    let room = (width - CAPTION - 10.).max(1.);
    let lines: Vec<_> = lines
        .into_iter()
        .map(|mut words| {
            words.wrap.max_width = room;
            Passage::styled(ui, words, FontId::proportional(12.), colors.muted)
        })
        .collect();
    let gaps = 3. * lines.len().saturating_sub(1) as f32;
    let high = lines.iter().map(Passage::height).sum::<f32>() + gaps;
    let height = high.max(caption.height()) + 6.;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
    let top = rect.top() + 3.;
    let mark = pos2(rect.left() + 7., top + caption.height() / 2.);
    icon.paint(
        ui,
        Rect::from_center_size(mark, Vec2::splat(14.)),
        colors.muted,
    );
    let id = response.id;
    caption.show(ui, pos2(rect.left() + BEFORE, top), id.with("caption"));
    let mut place = pos2(rect.left() + CAPTION + 10., top);
    for (index, line) in lines.into_iter().enumerate() {
        let height = line.height();
        line.show(ui, place, id.with(index));
        place.y += height + 3.;
    }
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;
    use togle_session::ProfileUsage;

    #[test]
    fn a_session_says_what_it_and_its_account_used() {
        let readings = ["12.3K tokens".to_owned(), "$0.42".to_owned()];
        let limit = |label: &'static str, used, resets_at| AccountLimit {
            label: label.into(),
            used,
            resets_at: Some(resets_at),
        };
        let facts = SessionFacts {
            model: Some("Opus 5"),
            updated: Some(1_790_000_000_000),
            away: Some("PC is offline."),
            usage: Some(SessionReadings {
                session: &readings,
                limits: vec![limit("5h", 81.96, 3_700_000), limit("Weekly", 7., 1_000)],
            }),
        };
        let stage = Stage::new(328.);
        let shown = stage.show(|ui| facts.show(ui, 100_000));
        let five = "5h 82% used · resets in 1h 0m";
        let week = "Weekly 7% used · reset due";
        for words in [
            "Opus 5",
            "PC is offline.",
            "This session",
            "$0.42",
            "Account limits",
            five,
            week,
        ] {
            assert!(shown.has(words), "{words}");
        }
        assert!(shown.says("Updated Sep "));
        // Both captions have the same room, so the readings line up.
        let left = shown.at("12.3K tokens").left();
        assert_eq!((left, left), (shown.at(five).left(), shown.at(week).left()));
        let before = SessionFacts::default();
        assert!(!stage.show(|ui| before.show(ui, 0)).says("This session"));
        let nothing = SessionFacts {
            usage: Some(SessionReadings::default()),
            ..before
        };
        let shown = stage.show(|ui| nothing.show(ui, 0));
        assert!(shown.has("Not reported") && !shown.has("Account limits"));
    }

    #[test]
    fn limits_belong_to_the_account_of_the_session() {
        let account = |provider, name: &str, used_percent| ProfileUsage {
            provider,
            name: name.into(),
            weekly_tokens: None,
            partial: false,
            limits: vec![LimitWindow {
                used_percent,
                duration_mins: Some(300),
                resets_at: Some(90),
            }],
            session_costs: Vec::new(),
            account: None,
        };
        let mut usage = AgentUsage {
            profiles: vec![
                account(Provider::Claude, "Work", 10),
                account(Provider::Claude, "Home", 20),
                account(Provider::Codex, "Home", 30),
            ],
            ..AgentUsage::default()
        };
        let used = |usage: &AgentUsage, provider, name| {
            let limits = AccountLimit::of(usage, provider, name);
            limits.first().map(|limit| (limit.used, limit.resets_at))
        };
        let home = used(&usage, Provider::Claude, Some("Home"));
        assert_eq!(home, Some((20., Some(90_000))));
        // Two accounts without a name for this session: nobody can tell.
        assert_eq!(used(&usage, Provider::Claude, None), None);
        assert_eq!(
            used(&usage, Provider::Codex, None),
            Some((30., Some(90_000)))
        );
        usage.profiles.remove(0);
        assert_eq!(
            used(&usage, Provider::Claude, Some("Other")),
            Some((20., Some(90_000)))
        );
    }
}
