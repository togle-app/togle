//! What the page shows of one letter.
use super::{
    Paper, ServicePanel,
    list::{Window, named},
};
use crate::services::{
    brief,
    found::{Found, Part, Place},
};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use togle_native_terminal::{
    pages::{
        inbox::{
            Card, Drafting, Face, InboxAction, Line, Message, Notice, Reply, Said, Source,
            TaskLink, kind, replies, thing, when,
        },
        route::{Agent, Issue, Route},
    },
    theme::Palette,
    ui::{AgentMark, Symbol},
};
use togle_session::{AgentProfile, ScheduledJob, Service, reading::access};

/// The day and the time, for a list of facts.
pub(super) fn moment(at: i64, zone: Tz) -> Option<String> {
    let at = DateTime::from_timestamp(at, 0)?.with_timezone(&zone);
    Some(at.format("%a, %b %-d · %-I:%M %p").to_string())
}

/// The first sentence, without its dot.
pub(super) fn first(words: &str) -> String {
    let first = words.split(". ").next().unwrap_or_default();
    first.trim_end_matches('.').to_owned()
}

impl ServicePanel {
    /// The way to the account of an agent on this computer.
    pub(super) fn route(&self, job: &ScheduledJob, workers: &[&AgentProfile]) -> Route {
        let key = &job.schedule.profile;
        let provider = brief::provider(key);
        let known = workers.iter().any(|worker| worker.schedule_key() == *key);
        let issue = if self.offline {
            Some(Issue::Offline)
        } else if !known && !workers.is_empty() {
            Some(Issue::Said("Its profile is gone from this computer".into()))
        } else {
            let said = || brief::trouble(job).map(|words| Issue::Said(first(&words)));
            self.access(job).or_else(said)
        };
        let label = kind(job.schedule.service).1;
        Route {
            agent: Some(Agent {
                mark: AgentMark::of(provider.key(), provider.label()),
                name: provider.label().into(),
                host: self.here(),
            }),
            service: label.into(),
            tool: label.into(),
            access: access(self.holds(job)).into(),
            issue,
        }
    }

    pub(super) fn letter(
        &self,
        p: &Palette,
        window: Window,
        one: &Found<'_>,
        (place, count): (usize, usize),
    ) -> Message {
        let (zone, today) = self.today();
        let now = Utc::now();
        let (symbol, label) = kind(one.service);
        let (thing, home) = thing(one.service);
        let blank = Paper::default();
        let paper = self.desk.papers.get(&one.key).unwrap_or(&blank);
        let talk = self.talk();
        let here = matches!(one.place, Place::Here(..));
        let host = match &one.place {
            Place::Here(..) => self.here(),
            Place::Paired(host, _) => host.name.to_owned(),
        };
        let reachable = self.target(one).is_some();
        let can_ask = talk.view.is_some_and(|view| view.can_ask);
        // Nothing to say while the conversation still loads.
        let unavailable = match talk.view {
            Some(view) => !view.can_ask,
            None => !reachable || here && !window.talks,
        };
        let task_id = talk.view.and_then(|view| view.task).or(one.task);
        let makes = here && window.talks;
        // A meeting that the letter asks for takes the place of the summary's
        // card, and the summary stands above it.
        let times = self.times_of(&one.key).filter(|_| !unavailable);
        // With no task yet, the card offers to make one. The top bar has it
        // when the card does not.
        let offer =
            (makes && can_ask && task_id.is_none() && times.is_none()).then_some(TaskLink::Make);
        let task = (makes && offer.is_none()).then(|| match task_id {
            Some(_) => TaskLink::Open("Open task".into()),
            None if talk.view.is_some() && !talk.busy => TaskLink::Make,
            None => TaskLink::Making,
        });
        let line = if one.service == Some(Service::Email) {
            let checked = one.at.and_then(|at| moment(at, zone));
            let due = one
                .due
                .map(|words| togle_native_terminal::pages::accounts::due(words, zone, today));
            let facts = [
                ("From", one.who.map(str::to_owned)),
                ("To", Some(format!("your {} account", one.account))),
                ("Due", due),
                ("Checked", checked),
            ];
            let facts = facts.into_iter();
            Line::To {
                address: format!("your {} account", one.account),
                details: facts
                    .filter_map(|(name, value)| Some((name.to_owned(), value?)))
                    .collect(),
                open: self.desk.details,
            }
        } else {
            let words = match one.channel {
                Some(channel) => format!("{label} · {channel}"),
                None => label.to_owned(),
            };
            Line::Channel(Source { symbol, words })
        };
        let words = replies(one.service, one.who, one.channel);
        let drafting = if paper.drafting.is_some() || talk.busy {
            Drafting::Busy
        } else if can_ask {
            Drafting::Ready
        } else {
            Drafting::Off
        };
        let snoozes = match &one.place {
            Place::Here(..) => window.notes,
            Place::Paired(..) => {
                let view = self.talks.view(&one.key);
                view.is_some_and(|view| view.note.is_some())
            }
        };
        let marks = match &one.place {
            Place::Here(..) => true,
            Place::Paired(..) => reachable,
        };
        let mut text = Vec::new();
        let card = if unavailable {
            Card::Unavailable(format!(
                "Geni is unavailable on {host}. You can still write a reply."
            ))
        } else if let Some(times) = times {
            text.push(one.next.into());
            Card::Times(times)
        } else {
            Card::Said(Said {
                words: one.next.into(),
                task: offer,
            })
        };
        Message {
            place,
            count,
            subject: one.title.into(),
            account: named(p, &one.account),
            thread: (!unavailable).then_some(window.talked),
            face: one.who.map_or(Face::Service(symbol), Face::of),
            name: one.who.unwrap_or(label).into(),
            time: when(one.at, &zone, now),
            line,
            text,
            signed: false,
            notices: notices(talk.problem, talk.view, paper, &host),
            card: Some(card),
            note: Some((
                Symbol::Info,
                format!("This is your agent’s summary. The full {thing} stays in {home}."),
            )),
            reply: Some(Reply {
                target: words.target,
                to: words.to,
                hint: words.hint,
                review: words.review,
                open: paper.writing || !paper.reply.trim().is_empty(),
                drafting,
            }),
            snoozed: snoozes.then_some(one.part == Part::Later),
            handled: marks.then_some(one.part == Part::Handled),
            task,
        }
    }
}

/// What is wrong with the letter or its reply now.
fn notices(
    problem: Option<&str>,
    view: Option<&togle_session::InboxDiscussion>,
    paper: &Paper,
    host: &str,
) -> Vec<Notice> {
    let mut all = Vec::new();
    if let Some(words) = problem {
        all.push(Notice {
            words: words.into(),
            actions: vec![("Try again".into(), InboxAction::Retry)],
        });
    } else if let Some(words) = view.and_then(|view| view.notice.clone()) {
        all.push(Notice {
            words,
            actions: Vec::new(),
        });
    }
    if paper.other.is_some() {
        all.push(Notice {
            words: "Another device changed this draft.".into(),
            actions: vec![
                ("Use that one".into(), InboxAction::Keep(false)),
                ("Keep mine".into(), InboxAction::Keep(true)),
            ],
        });
    }
    if let Some(words) = &paper.suggested {
        all.push(Notice {
            words: format!("Geni suggests: “{words}”"),
            actions: vec![
                ("Replace my draft".into(), InboxAction::Suggestion(true)),
                ("Keep mine".into(), InboxAction::Suggestion(false)),
            ],
        });
    }
    if paper.locked {
        all.push(Notice {
            words: format!("The draft on {host} has text that stays there. Change it there."),
            actions: Vec::new(),
        });
    }
    if paper.too_long() {
        all.push(Notice {
            words: "This draft is too long to share with your other devices.".into(),
            actions: Vec::new(),
        });
    }
    all
}
