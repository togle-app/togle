//! The list of the Inbox with its filters, and what stands behind each row.
use super::{Around, Kept, ServicePanel};
use crate::services::{
    ServiceDestination,
    found::{Found, Part, Place},
};
use chrono::Utc;
use eframe::egui::{self, Vec2};
use std::cmp::Reverse;
use togle_native_terminal::{
    pages::{
        accounts::{account, due},
        inbox::{
            Account, Connect, Detail, Face, Filter, Group, Inbox, InboxAction, List, Mailbox,
            Nothing, Row, Source, Start, StartAccount, StartAction, Summary, kind, start, until,
            when,
        },
        recover::{self, Recovery},
    },
    theme::{Palette, palette},
    ui::Symbol,
    view,
};
use togle_session::{AgentProfile, Service};

/// The page, and what its lists and rows stand for.
pub(super) struct Shown {
    pub page: Inbox,
    /// The accounts after the first choice, which stands for all of them.
    pub accounts: Vec<String>,
    pub sources: Vec<Service>,
    /// The letters in the order of the list.
    pub order: Vec<Kept>,
    pub troubles: Vec<Trouble>,
}

/// What a line about a problem leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Trouble {
    /// Asks Geni to look at the account.
    Ask(String),
    Device(String),
}

#[derive(Clone, Copy)]
pub(super) struct Window {
    pub size: Vec2,
    pub narrow: bool,
    /// The panel of Geni is open.
    pub geni: bool,
    /// Geni shows the coordinator of the Inbox.
    pub managing: bool,
    /// Geni has a conversation about the open letter.
    pub talked: bool,
    /// The host has a conversation about each letter.
    pub talks: bool,
    /// The host keeps a reply, a later time and what someone opened.
    pub notes: bool,
}

fn add<T: PartialEq>(all: &mut Vec<T>, one: T) {
    if !all.contains(&one) {
        all.push(one);
    }
}

impl ServicePanel {
    /// The letters that fit the account, the source and the words.
    fn matches<'a, 'f>(&self, found: &'a [Found<'f>]) -> impl Iterator<Item = &'a Found<'f>> {
        let desk = &self.desk;
        let query = desk.search.as_deref().unwrap_or_default().trim();
        let query = query.to_lowercase();
        found.iter().filter(move |one| {
            let words = [
                one.title,
                one.next,
                one.who.unwrap_or_default(),
                one.channel.unwrap_or_default(),
                &one.account,
            ];
            let words = words.join(" ") + " " + kind(one.service).1;
            desk.account
                .as_ref()
                .is_none_or(|name| *name == one.account)
                && desk
                    .source
                    .is_none_or(|service| one.service == Some(service))
                && words.to_lowercase().contains(&query)
        })
    }

    /// The letters that the list shows, in its order.
    pub(super) fn rows<'a, 'f>(&self, found: &'a [Found<'f>]) -> Vec<&'a Found<'f>> {
        let mailbox = self.desk.mailbox;
        let shows = |one: &&Found<'_>| match mailbox {
            Mailbox::Priority => matches!(one.part, Part::Turn | Part::Know),
            Mailbox::All => true,
            Mailbox::Later => one.part == Part::Later,
            Mailbox::Handled => one.part == Part::Handled,
        };
        let mut rows: Vec<_> = self.matches(found).filter(shows).collect();
        if mailbox == Mailbox::All {
            rows.sort_by_key(|one| Reverse(one.at));
        }
        rows
    }

    /// Someone searches, and the words are somewhere else than in this view.
    fn hidden_matches(&self, found: &[Found<'_>]) -> bool {
        let searches = self.desk.search.as_ref();
        searches.is_some_and(|words| !words.trim().is_empty())
            && self.rows(found).is_empty()
            && self.matches(found).next().is_some()
    }

    /// Everyone who reads a service, here and on the paired computers, with
    /// the account.
    fn readers(&self) -> Vec<(String, Option<Service>)> {
        let mut all = Vec::new();
        for job in self.sources() {
            let service = job.schedule.service;
            add(&mut all, (account(&job.schedule.title, service), service));
        }
        for known in self.group.known.values() {
            for check in known.checks.iter().filter(|check| check.service.is_inbox()) {
                let service = Some(check.service);
                add(&mut all, (account(&check.source, service), service));
            }
        }
        for one in self.found() {
            add(&mut all, (one.account, one.service));
        }
        all
    }

    /// Nobody reads anything for this window yet.
    pub(super) fn starts(&self) -> bool {
        self.jobs.is_some()
            && !self.offline
            && !self.group.feed.checking()
            && self.readers().is_empty()
    }

    pub(super) fn show_start(
        &mut self,
        ctx: &egui::Context,
        around: Around<'_>,
    ) -> Option<ServiceDestination> {
        let p = palette(&ctx.style().visuals);
        let mut names = Vec::new();
        for worker in around.workers {
            add(&mut names, worker.name.as_str());
        }
        let tools = |name: &str| {
            let workers = around.workers.iter().filter(|worker| worker.name == name);
            let label = |worker: &&AgentProfile| worker.provider.label().to_owned();
            workers.map(label).collect()
        };
        let accounts = names.iter().map(|name| StartAccount {
            name: (*name).to_owned(),
            address: String::new(),
            tools: tools(name),
        });
        let page = Start {
            accounts: accounts.collect(),
            phone: false,
            narrow: view::narrow(ctx),
            app: ctx.content_rect().width(),
            managing: around.managing,
        };
        let seen = view::page(ctx, |ui| view::show(ui, ui.max_rect(), start(p, &page)));
        let mut next = None;
        for action in seen.actions {
            next = Some(match action {
                StartAction::Settings => ServiceDestination::Tools,
                StartAction::Manage => ServiceDestination::Manage,
                StartAction::Skip => ServiceDestination::Terminal,
                StartAction::Geni | StartAction::Ask => {
                    let page = togle_session::group_reports::Page::Inbox;
                    ServiceDestination::AskGeni(page.into())
                }
                StartAction::Account(at) => {
                    let name = names.get(at);
                    let mut workers = around.workers.iter();
                    let worker = workers.find(|worker| Some(&worker.name.as_str()) == name)?;
                    self.error = None;
                    self.desk.connect_with(worker.schedule_key());
                    ctx.request_repaint();
                    continue;
                }
            });
        }
        next
    }

    pub(super) fn shown(&self, p: &Palette, window: Window) -> Shown {
        let desk = &self.desk;
        let found = self.found();
        let rows = self.rows(&found);
        let readers = self.readers();
        let mut accounts = Vec::new();
        let mut services = Vec::new();
        for (name, service) in &readers {
            add(&mut accounts, name.clone());
            if desk.account.as_ref().is_none_or(|account| account == name) {
                services.extend(*service);
            }
        }
        let sources = Service::INBOX
            .into_iter()
            .filter(|one| services.contains(one));
        let sources: Vec<_> = sources.collect();
        let place = |at: Option<usize>| at.map_or(0, |at| at + 1);
        let chosen = desk.account.as_ref();
        let chosen = accounts.iter().position(|name| Some(name) == chosen);
        let service = sources.iter().position(|one| Some(*one) == desk.source);
        let names = |first: &str, rest: Vec<String>| {
            let first = std::iter::once(first.to_owned());
            first.chain(rest).collect()
        };
        let labels = sources.iter().map(|one| one.label().to_owned()).collect();

        let open = desk.open.as_ref().and_then(|kept| kept.find(&found));
        let lit = !window.narrow || desk.reading;
        let now = Utc::now();
        let (zone, today) = self.today();
        let row = |one: &Found<'_>| {
            let (symbol, label) = kind(one.service);
            let paper = desk.papers.get(&one.key);
            let written = paper.map(|paper| paper.reply.trim()).or(one.reply);
            let written = written.filter(|words| !words.is_empty());
            let words = written.unwrap_or(one.next);
            let sealed = matches!(one.place, Place::Paired(_, item) if item.access.is_none());
            let mark = if sealed {
                Some((Symbol::Lock, "Summary only".to_owned()))
            } else if let Some(at) = one.snoozed {
                Some((Symbol::Clock, until(at, &zone, now)))
            } else if one.handled {
                Some((Symbol::Check, "Handled".to_owned()))
            } else if one.task.is_some() {
                Some((Symbol::Tasks, "Task".to_owned()))
            } else {
                one.due
                    .map(|words| (Symbol::Calendar2, due(words, zone, today)))
            };
            Row {
                key: one.key.0.clone(),
                face: one.who.map_or(Face::Service(symbol), Face::of),
                name: one.who.unwrap_or(label).to_owned(),
                time: when(one.at, &zone, now),
                unread: one.unread(),
                selected: lit && open.is_some_and(|open| open.key == one.key),
                subject: one.title.into(),
                draft: written.is_some(),
                words: words.split_whitespace().collect::<Vec<_>>().join(" "),
                account: named(p, &one.account),
                source: Source {
                    symbol,
                    words: one.channel.unwrap_or(label).to_owned(),
                },
                mark,
            }
        };
        let group = |title: &str, part: Option<Part>| {
            let rows = rows.iter();
            let rows = rows.filter(|one| part.is_none_or(|part| part == one.part));
            Group {
                title: title.into(),
                rows: rows.map(|one| row(one)).collect(),
            }
        };
        let groups = match desk.mailbox {
            Mailbox::Priority => vec![
                group("Your turn", Some(Part::Turn)),
                group("Worth knowing", Some(Part::Know)),
            ],
            Mailbox::All => vec![group("All messages", None)],
            Mailbox::Later => vec![group("Snoozed", None)],
            Mailbox::Handled => vec![group("Handled", None)],
        };
        let groups: Vec<_> = groups
            .into_iter()
            .filter(|group| !group.rows.is_empty())
            .collect();

        let mut troubles = Vec::new();
        let (mut trouble, mut recovery) = (Vec::new(), Vec::new());
        for (leads, words, one) in self.troubles() {
            troubles.push(leads);
            trouble.push(words);
            recovery.push(one);
        }
        let hidden = self.hidden_matches(&found);
        let nobody = self.nobody(&found, &readers);
        let nothing = groups.is_empty().then(|| self.nothing(found.len(), hidden));
        let detail = match (&desk.open, open) {
            (Some(_), Some(one)) => {
                let at = rows.iter().position(|row| row.key == one.key);
                let place = (at.unwrap_or(0), if at.is_some() { rows.len() } else { 0 });
                if matches!(one.place, Place::Paired(_, item) if item.access.is_none()) {
                    Detail::Summary(Box::new(self.summary(p, one)))
                } else {
                    Detail::Message(Box::new(self.letter(p, window, one, place)))
                }
            }
            (Some(kept), None) => Detail::Nothing(self.gone(kept)),
            (None, _) => Detail::Nothing(self.empty(hidden)),
        };
        let page = Inbox {
            narrow: window.narrow,
            phone: false,
            geni: window.geni,
            window: window.size,
            reading: desk.reading,
            list: List {
                searching: desk.search.is_some(),
                managing: window.managing,
                accounts: Filter {
                    options: names("All accounts", accounts.clone()),
                    chosen: place(chosen),
                },
                sources: Filter {
                    options: names("All sources", labels),
                    chosen: place(service),
                },
                mailbox: desk.mailbox,
                compose: true,
                trouble,
                recovery,
                groups,
                nothing,
                summary: !readers.is_empty() && nobody.is_none(),
                nobody,
            },
            detail,
        };
        Shown {
            page,
            accounts,
            sources,
            order: rows.iter().map(|one| Kept::of(one)).collect(),
            troubles,
        }
    }

    /// A letter whose computer shares only what its agent says about it.
    fn summary(&self, p: &Palette, one: &Found<'_>) -> Summary {
        let (_, label) = kind(one.service);
        let host = match &one.place {
            Place::Paired(host, _) => host.name.to_owned(),
            Place::Here(..) => self.here(),
        };
        let time = when(one.at, &self.zone(), Utc::now());
        let parts = [
            Some(one.who.unwrap_or(label).to_owned()),
            Some(one.channel.unwrap_or(label).to_owned()),
            Some(time).filter(|time| !time.is_empty()),
        ];
        Summary {
            account: named(p, &one.account),
            subject: one.title.into(),
            meta: parts.into_iter().flatten().collect::<Vec<_>>().join(" · "),
            words: one.next.into(),
            note: format!(
                "To open the conversation or reply, enable Allow Inbox conversations on {host}."
            ),
        }
    }

    /// What keeps an agent from its account, one line for each. A failed check
    /// of this computer brings its buttons, also while it runs again.
    fn troubles(&self) -> Vec<(Trouble, String, Option<Recovery>)> {
        let desk = &self.desk;
        let listed = |account: &str, service: Service| {
            service.is_inbox()
                && desk.source.is_none_or(|wanted| wanted == service)
                && desk.account.as_ref().is_none_or(|name| name == account)
        };
        let line = |account: String, services: &[Service], why: &str| {
            let labels: Vec<_> = services.iter().map(|one| one.label()).collect();
            let labels = labels.join(", ");
            let mut words = vec![account];
            if words[0] != labels {
                words.push(labels);
            }
            words.push(why.trim_end_matches('.').to_owned());
            words.join(" · ")
        };
        let ask = |account: &str| Trouble::Ask(format!("Check my {account} inbox"));
        let recoveries = self.recoveries();
        let problems = self.account_problems().into_iter();
        let others = problems.filter(|problem| {
            problem.device.is_some() || !recoveries.iter().any(|one| one.failure.job == problem.job)
        });
        let others = others.filter_map(|problem| {
            let why = problem.reason();
            let mut services = problem.services;
            services.retain(|one| listed(&problem.account, *one));
            if services.is_empty() {
                return None;
            }
            let leads = match problem.device {
                Some(device) if problem.offline => Trouble::Device(device),
                _ => ask(&problem.account),
            };
            Some((leads, line(problem.account, &services, &why), None))
        });
        let others: Vec<_> = others.collect();
        let failed = recoveries.into_iter();
        let failed = failed.filter(|one| listed(&one.account, one.service));
        let failed = failed.map(|one| {
            // The name of the check stands in the line already.
            let why = one.pick();
            let why = why.or_else(|| one.problem.split(". ").next());
            let words = line(one.account.clone(), &[one.service], why.unwrap_or_default());
            (ask(&one.account), words, Some(one))
        });
        failed.chain(others).collect()
    }

    /// There are no letters, and something keeps every agent from the account
    /// and the service that the list is limited to.
    fn nobody(
        &self,
        found: &[Found<'_>],
        readers: &[(String, Option<Service>)],
    ) -> Option<Connect> {
        let desk = &self.desk;
        let listed = |name: &str, service: Option<Service>| {
            desk.account.as_ref().is_none_or(|account| account == name)
                && desk.source.is_none_or(|source| service == Some(source))
        };
        if found.iter().any(|one| listed(&one.account, one.service)) {
            return None;
        }
        let problems = self.account_problems();
        let recoveries = self.recoveries();
        // A check that runs again has not reached its account yet.
        let failed = |name: &str, service: Service| {
            let mut own = recoveries.iter();
            own.find(|one| one.account == name && one.service == service)
        };
        let problem = |name: &str, service: Service| {
            let mut shut = problems.iter().filter(|one| one.shut);
            shut.find(|one| one.account == name && one.services.contains(&service))
        };
        let wanted = readers
            .iter()
            .filter(|(name, service)| listed(name, *service));
        let wanted: Vec<_> = wanted
            .filter_map(|(name, service)| Some((name, (*service)?)))
            .collect();
        let why: Option<Vec<_>> = wanted
            .iter()
            .map(|(name, service)| match problem(name, *service) {
                Some(one) => Some(one.reason()),
                None => failed(name, *service).map(|one| one.problem.clone()),
            })
            .collect();
        let why = why?.into_iter().next()?;
        let recover: Vec<Recovery> = wanted
            .iter()
            .filter_map(|(name, service)| failed(name, *service).cloned())
            .collect();
        let one = desk.account.is_some() && desk.source.is_some();
        let label = desk.source.map(Service::label);
        let (title, words) = match recover::waiting(&recover) {
            Some(one) => (one.title, one.list.to_owned()),
            None if recover.is_empty() => {
                let what = label.unwrap_or("your tools");
                (
                    "Inbox unavailable",
                    format!("Choose an account for {what}."),
                )
            }
            None => ("Inbox unavailable", recover::ways(&recover).to_owned()),
        };
        Some(Connect {
            what: label.unwrap_or("inbox").to_owned(),
            why: one.then_some(why),
            list: (title.into(), words),
            recover,
        })
    }

    /// An agent looks for the first time, so there is nothing to say yet.
    fn first_check(&self) -> bool {
        let mut sources = self.sources();
        sources.any(|job| {
            let runs = job.latest.as_ref().is_some_and(|run| run.state.active());
            runs && self.inbox.report(job.id).is_none()
        }) || self.group.feed.checking()
    }

    /// What the list says without letters. `all` is how many there are
    /// without a filter.
    fn nothing(&self, all: usize, hidden: bool) -> Nothing {
        let desk = &self.desk;
        let others = "Other conversations are still in All.";
        let searches = desk.search.as_ref();
        let searches = searches.is_some_and(|words| !words.trim().is_empty());
        let (title, words) = if hidden {
            (
                "No matches in this view",
                "Matching conversations are in All.",
            )
        } else if searches {
            ("No messages found", "Try a different word or account.")
        } else if self.jobs.is_none() || all == 0 && self.first_check() {
            (
                "Checking your accounts",
                "New messages show here after the check.",
            )
        } else if all == 0 {
            (
                "No messages yet",
                "Your agents put what needs you here after each check.",
            )
        } else {
            match desk.mailbox {
                Mailbox::Later => ("Nothing snoozed", others),
                Mailbox::Handled => ("Nothing handled yet", others),
                Mailbox::Priority | Mailbox::All => ("You’re caught up", others),
            }
        };
        let offer = if hidden {
            Some(("Show matching messages", InboxAction::ShowMatches))
        } else if searches || all > 0 && desk.mailbox != Mailbox::All {
            Some(("See all messages", InboxAction::ShowAll))
        } else {
            None
        };
        Nothing {
            title: title.into(),
            words: words.into(),
            offer: offer.map(|(words, action)| (words.into(), action)),
        }
    }

    /// The same beside the list.
    fn empty(&self, hidden: bool) -> Nothing {
        let searches = self.desk.search.as_ref();
        let searches = searches.is_some_and(|words| !words.trim().is_empty());
        let (title, words) = if hidden {
            (
                "No matches in this view",
                "Open All to see the matching conversations.",
            )
        } else if searches {
            ("No matches", "Choose another view or search all messages.")
        } else {
            (
                "Nothing to show",
                "Choose another view or search all messages.",
            )
        };
        Nothing {
            title: title.into(),
            words: words.into(),
            offer: None,
        }
    }

    /// The newest check does not list what someone opened. A reply that they
    /// wrote there stays theirs.
    fn gone(&self, kept: &Kept) -> Nothing {
        let paper = self.desk.papers.get(&kept.key);
        let writes = paper.is_some_and(|paper| !paper.reply.trim().is_empty());
        let (words, offer) = if writes {
            (
                "The newest check doesn’t list it. Your draft is still here.",
                ("Copy my draft", InboxAction::CopyDraft),
            )
        } else {
            (
                "The newest check doesn’t list it anymore.",
                ("Show all", InboxAction::ShowAll),
            )
        };
        Nothing {
            title: "This message left the Inbox".into(),
            words: words.into(),
            offer: Some((offer.0.into(), offer.1)),
        }
    }
}

pub(super) fn named(p: &Palette, name: &str) -> Account {
    Account {
        name: name.to_owned(),
        color: view::account_color(p, name),
    }
}
