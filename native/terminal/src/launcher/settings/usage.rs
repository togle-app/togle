//! What the agents used in the last seven days, on every computer that says
//! it, and how much of a plan stays for the person.
use super::{Launcher, show};
use eframe::egui::Context;
use std::time::{SystemTime, UNIX_EPOCH};
use togle_native_terminal::{
    pages::settings::account_usage::{Press, Source, page},
    theme,
    ui::Symbol,
};
use togle_session::geni_manage::Command;

#[derive(Default)]
pub(in crate::launcher) struct UsagePage {
    /// The key of the computer that shows alone.
    only: Option<String>,
}

impl Launcher {
    pub(super) fn show_usage_settings(&mut self, ctx: &Context) -> bool {
        let computers = self.computers();
        let known = self.settings.control.read(&mut self.client);
        let reserve = known.map(|control| control.reserve);
        let reserve = reserve.ok_or("Update Togle on this computer to choose a reserve.");
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.unwrap_or_default().as_secs();
        let readings = self.usage.everywhere(ctx, &mut self.client, &self.paired);
        let sources: Vec<_> = readings
            .into_iter()
            .map(|(device, name, reading)| {
                let own = |computer: &&super::super::computers::Computer| {
                    computer.device.as_deref() == device
                };
                let computer = computers.iter().find(own);
                Source {
                    key: device.unwrap_or_default().to_owned(),
                    name: computer.map_or(name, |computer| &computer.name).to_owned(),
                    symbol: computer.map_or(Symbol::Laptop, |computer| computer.symbol()),
                    reading,
                }
            })
            .collect();
        let settings = &mut self.settings;
        let only = settings.usage.only.as_ref();
        let only = only.and_then(|key| sources.iter().position(|source| source.key == *key));
        let problem = settings.control.problem.as_deref();
        let page = page(
            theme::palette(&ctx.style().visuals),
            &sources,
            only,
            reserve,
            problem,
            now,
            &|press| press,
        );
        let (pressed, close) = show(ctx, &mut settings.place, page);
        let mut again = None;
        for press in pressed {
            match press {
                Press::Only(at) => settings.usage.only = at.map(|at| sources[at].key.clone()),
                Press::Again(at) => again = Some(sources[at].key.clone()),
                Press::Reserve(percent) => {
                    let command = Command::Reserve { percent };
                    settings.control.change(&mut self.client, command);
                }
            }
        }
        drop(sources);
        if let Some(key) = again {
            self.usage.ask_again(&key);
            ctx.request_repaint();
        }
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::settings::Bench;
    use serde_json::json;
    use togle_native_terminal::{pages::settings::Section, ui::UsageReading};
    use togle_session::AgentUsage;

    const NOW: u64 = 1_800_000_000;

    fn report(profiles: serde_json::Value) -> AgentUsage {
        serde_json::from_value(json!({"pending": false, "unavailable": false,
            "partial": false, "checked_at": NOW, "profiles": profiles}))
        .unwrap()
    }

    fn profile(
        name: &str,
        tokens: u64,
        mark: Option<&str>,
        used: u16,
        hours: u64,
    ) -> serde_json::Value {
        json!({"provider": "codex", "name": name, "weekly_tokens": tokens, "partial": false,
            "limits": [{"used_percent": used, "duration_mins": 10_080,
                "resets_at": NOW + hours * 3600}], "session_costs": [], "account": mark})
    }

    fn source<'a>(key: &str, name: &str, reading: UsageReading<'a>) -> Source<'a> {
        Source {
            key: key.into(),
            name: name.into(),
            symbol: Symbol::Laptop,
            reading,
        }
    }

    fn read(sources: &[Source<'_>], only: Option<usize>, reserve: Result<u8, &str>) -> Bench {
        let mut bench = Bench::new(Section::Usage);
        bench.show(&mut |ctx, place| {
            let page = page(
                theme::palette(&ctx.style().visuals),
                sources,
                only,
                reserve,
                None,
                NOW,
                &|press: Press| press,
            );
            show(ctx, place, page);
        });
        bench
    }

    #[test]
    fn two_computers_with_one_account_show_its_limit_once() {
        let here = report(json!([
            profile("Work", 81_000, Some("a1"), 40, 70),
            profile("Personal", 14_600, Some("b2"), 14, 120),
        ]));
        let there = report(json!([profile("Work", 45_000, Some("a1"), 42, 70)]));
        let sources = [
            source("", "Studio PC", UsageReading::Report(&here)),
            source("t", "VEGA", UsageReading::Report(&there)),
        ];
        let bench = read(&sources, None, Ok(20));
        for words in [
            "140,600 tokens",
            "126,000",
            "42% of weekly limit",
            "Resets in 3 days",
            "Studio PC · 81,000",
            "VEGA · 45,000",
            "Studio PC · 14,600",
        ] {
            assert!(bench.says(words), "{words}: {:#?}", bench.texts());
        }
        assert!(!bench.says("40% of weekly limit"));
        assert!(bench.offers("Keep in reserve: 20%"));

        let bench = read(&sources, Some(1), Ok(20));
        assert!(bench.says("45,000 tokens") && !bench.says("Studio PC · 81,000"));
    }

    #[test]
    fn a_computer_that_does_not_share_or_answer_says_so_without_a_number() {
        let sources = [
            source("", "Studio PC", UsageReading::Private),
            source("t", "VEGA", UsageReading::Unavailable),
        ];
        let bench = read(
            &sources,
            None,
            Err("Update Togle on this computer to choose a reserve."),
        );
        assert!(bench.says("Studio PC doesn’t share its agent usage."));
        assert!(bench.says("Couldn’t read the usage on VEGA."));
        assert!(bench.offers("Try again") && !bench.says("tokens"));
        assert!(bench.says("Update Togle on this computer to choose a reserve."));
    }
}
