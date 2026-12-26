//! What the agents used in the last seven days, on every computer that says
//! it. The window and the phone show the same page.
use super::{Block, End, Limit, Page, Part, Pick, Row, Seg, Usage, Word};
use crate::{
    theme::Palette,
    ui::{Symbol, UsageReading, usage_words as words},
    view::account_color,
};
use togle_session::{AgentUsage, LimitWindow, Provider};

const RESERVES: [u8; 6] = [0, 10, 20, 30, 40, 50];

#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    /// Only this computer, or all of them.
    Only(Option<usize>),
    Again(usize),
    Reserve(u8),
}

/// A computer and what it says.
pub struct Source<'a> {
    pub key: String,
    pub name: String,
    pub symbol: Symbol,
    pub reading: UsageReading<'a>,
}

/// One account, with what every computer used of it.
#[derive(Debug, PartialEq)]
struct Account {
    provider: Provider,
    names: Vec<String>,
    /// Two computers with the same mark use the same account.
    mark: Option<String>,
    tokens: Option<u64>,
    parts: Vec<(usize, u64)>,
    limits: Vec<LimitWindow>,
    costs: Vec<String>,
    partial: bool,
}

/// The newer of two readings of one limit. Its next start lies later, or more
/// of it is used.
fn newer(one: &LimitWindow, other: &LimitWindow) -> bool {
    (one.resets_at, one.used_percent) > (other.resets_at, other.used_percent)
}

/// The accounts behind the reports. An account without a mark stays apart,
/// because its name alone doesn't say whose it is.
fn accounts<'a>(reports: impl Iterator<Item = (usize, &'a AgentUsage)>) -> Vec<Account> {
    let mut accounts: Vec<Account> = Vec::new();
    for (source, report) in reports {
        for profile in &report.profiles {
            let same = |account: &&mut Account| {
                account.provider == profile.provider
                    && account.mark.is_some()
                    && account.mark == profile.account
            };
            let account = match accounts.iter_mut().find(same) {
                Some(account) => account,
                None => {
                    accounts.push(Account {
                        provider: profile.provider,
                        names: Vec::new(),
                        mark: profile.account.clone(),
                        tokens: None,
                        parts: Vec::new(),
                        limits: Vec::new(),
                        costs: Vec::new(),
                        partial: false,
                    });
                    accounts.last_mut().expect("the account was just added")
                }
            };
            let name = &profile.name;
            let known = account
                .names
                .iter()
                .any(|own| own.eq_ignore_ascii_case(name));
            if !known && !name.is_empty() && name != profile.provider.label() {
                account.names.push(name.clone());
            }
            if let Some(tokens) = profile.weekly_tokens {
                account.partial |= profile.partial;
                account.tokens = Some(account.tokens.unwrap_or_default().saturating_add(tokens));
                match account.parts.iter_mut().find(|(own, _)| *own == source) {
                    Some((_, sum)) => *sum = sum.saturating_add(tokens),
                    None => account.parts.push((source, tokens)),
                }
            }
            for limit in &profile.limits {
                let own = |known: &&mut LimitWindow| known.duration_mins == limit.duration_mins;
                match account.limits.iter_mut().find(own) {
                    Some(known) if newer(limit, known) => *known = limit.clone(),
                    Some(_) => {}
                    None => account.limits.push(limit.clone()),
                }
            }
            account
                .costs
                .extend(profile.session_costs.iter().map(words::money));
        }
    }
    accounts
}

fn limit(window: &LimitWindow, now: u64) -> Limit {
    let used = window.used_percent.min(100);
    let name = match words::window_label(window) {
        name if name == "Account limit" => "account limit".to_owned(),
        name => format!("{} limit", name.to_lowercase()),
    };
    Limit {
        used: f32::from(used) / 100.,
        words: format!("{used}% of {name}"),
        resets: window
            .resets_at
            .map(|at| resets(at.saturating_sub(now)))
            .unwrap_or_default(),
    }
}

/// "Resets in 3 days". Below two days the hours count.
fn resets(seconds: u64) -> String {
    const DAY: u64 = 24 * 60 * 60;
    if seconds >= 2 * DAY {
        format!("Resets in {} days", (seconds + DAY / 2) / DAY)
    } else {
        format!("Resets in {}", words::countdown(seconds))
    }
}

fn block(p: &'static Palette, account: Account, sources: &[Source<'_>], now: u64) -> Usage {
    let mut notes = account.costs;
    for cost in &mut notes {
        cost.insert_str(0, "Session · ");
    }
    if account.partial {
        let why = "Some records could not be read, so the real number may be higher.";
        notes.push(why.into());
    }
    let limits = words::current(account.limits.iter(), now);
    Usage {
        mark: account.provider.into(),
        name: account.provider.label().into(),
        account: (!account.names.is_empty()).then(|| {
            let name = account.names.join(", ");
            let color = account_color(p, &account.names[0]);
            (name, color)
        }),
        total: account
            .tokens
            .map(|sum| words::exact(sum.into()))
            .unwrap_or_default(),
        limits: limits
            .into_iter()
            .map(|window| limit(window, now))
            .collect(),
        parts: account
            .parts
            .iter()
            .map(|(at, tokens)| {
                let source = &sources[*at];
                let tokens = words::exact((*tokens).into());
                (source.symbol, format!("{} · {tokens}", source.name))
            })
            .collect(),
        note: notes.join(" "),
    }
}

/// What the page says about a computer without a report.
fn silent<K>(
    at: usize,
    source: &Source<'_>,
    alone: bool,
    set: &impl Fn(Press) -> K,
) -> Option<Vec<Word<K>>> {
    let name = &source.name;
    let plain = |words: String| Some(vec![Word::Plain(words)]);
    match source.reading {
        UsageReading::Report(report) if !report.unavailable => {
            let none = report.profiles.is_empty();
            let words = if report.pending {
                format!("Reading the usage on {name}…")
            } else {
                format!("No agent usage reported on {name} yet.")
            };
            none.then(|| vec![Word::Plain(words)])
        }
        UsageReading::Loading => plain(format!("Reading the usage on {name}…")),
        UsageReading::Private if alone => None,
        UsageReading::Private => plain(format!("{name} doesn’t share its agent usage.")),
        UsageReading::Offline => plain(format!("{name} is offline.")),
        UsageReading::Unavailable | UsageReading::Report(_) => Some(vec![
            Word::Plain(format!("Couldn’t read the usage on {name}. ")),
            Word::Link("Try again".into(), set(Press::Again(at))),
        ]),
    }
}

/// `reserve` is the choice on this computer, or why nobody can choose it.
pub fn page<K>(
    p: &'static Palette,
    sources: &[Source<'_>],
    only: Option<usize>,
    reserve: Result<u8, &str>,
    problem: Option<&str>,
    now: u64,
    set: &impl Fn(Press) -> K,
) -> Page<'static, K> {
    let mut page: Page<'static, K> = Vec::new();
    if sources.len() > 1 {
        let all = ("All devices".to_owned(), None, set(Press::Only(None)));
        let rows = sources.iter().enumerate();
        let rows = rows.map(|(at, own)| (own.name.clone(), None, set(Press::Only(Some(at)))));
        page.push(Part::Seg(Seg {
            label: "Usage devices".into(),
            chosen: only.map_or(0, |at| at + 1),
            options: std::iter::once(all).chain(rows).collect(),
        }));
    }
    let shown = |at: &usize| only.is_none_or(|only| only == *at);
    let reports = sources.iter().enumerate().filter_map(|(at, source)| {
        let UsageReading::Report(report) = source.reading else {
            return None;
        };
        (shown(&at) && !report.unavailable).then_some((at, report))
    });
    let mut accounts = accounts(reports.clone());
    let partial = accounts.iter().any(|account| account.partial);
    let counted = accounts.iter().filter_map(|account| account.tokens);
    if reports
        .clone()
        .any(|(_, report)| !report.profiles.is_empty())
    {
        let sum: u128 = counted.map(u128::from).sum();
        let least = if partial { "At least " } else { "" };
        let words = if sources.len() > 1 {
            "Usage adds up by device. Each verified account’s limit appears once, even when several computers use it."
        } else {
            "Agents report their own usage. Each verified account’s limit appears once."
        };
        page.push(Part::Total(
            "Last 7 days".into(),
            format!("{least}{} tokens", words::exact(sum)),
            words.into(),
        ));
    }
    accounts.retain(|account| {
        account.tokens.is_some_and(|sum| sum > 0)
            || !account.limits.is_empty()
            || !account.costs.is_empty()
    });
    // The account that was used most comes first, and nothing jumps between
    // two equal ones.
    accounts.sort_by_key(|account| std::cmp::Reverse(account.tokens));
    let blocks = accounts.into_iter();
    page.extend(blocks.map(|account| Part::Usage(block(p, account, sources, now))));
    let quiet = sources.iter().enumerate().filter(|(at, _)| shown(at));
    page.extend(
        quiet
            .filter_map(|(at, source)| silent(at, source, false, set))
            .map(Part::Small),
    );
    let (chosen, note) = match reserve {
        Ok(chosen) => (Some(chosen), "Automatic tasks keep at least 10% available."),
        Err(why) => (None, why),
    };
    let mut options: Vec<_> = RESERVES.into();
    options.extend(chosen.filter(|own| !RESERVES.contains(own)));
    options.sort_unstable();
    let at = chosen.and_then(|own| options.iter().position(|percent| *percent == own));
    let options = options
        .into_iter()
        .map(|percent| (format!("{percent}%"), set(Press::Reserve(percent))));
    let pick = Pick::new("Keep in reserve", at, options.collect());
    let row = Row::new("Keep in reserve").note(note);
    let end = pick.enabled(chosen.is_some()).hint("10%");
    page.push(Block::default().line(row.end(End::Pick(end))).into());
    page.extend(problem.map(|words| Part::Problem(words.to_owned())));
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

    #[test]
    fn accounts_that_nobody_can_tell_apart_keep_their_own_limits() {
        let here = report(json!([profile("Work", 10, None, 40, 70)]));
        let there = report(json!([profile("Work", 20, None, 42, 70)]));
        let found = accounts([(0, &here), (1, &there)].into_iter());
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|account| account.limits.len() == 1));
    }

    #[test]
    fn a_limit_says_when_it_starts_again() {
        assert_eq!(resets(70 * 3600), "Resets in 3 days");
        assert_eq!(resets(30 * 3600), "Resets in 1d 6h");
        assert_eq!(resets(50 * 60), "Resets in 50m");
    }
}
