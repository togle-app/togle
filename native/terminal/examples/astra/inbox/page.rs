//! The messages of the sample workspace.
use super::route::route;
use crate::sample;
use eframe::egui::Vec2;
use togle_native_terminal::{
    pages::{inbox::*, route::Issue},
    theme::Palette,
    ui::Symbol,
};

pub struct Mail {
    pub id: &'static str,
    pub who: &'static str,
    pub letters: &'static str,
    pub address: &'static str,
    pub personal: bool,
    pub service: &'static str,
    /// Its channel or its issue.
    pub channel: Option<&'static str>,
    pub time: &'static str,
    pub subject: &'static str,
    pub preview: &'static str,
    pub body: &'static [&'static str],
    pub summary: &'static str,
    pub draft: &'static str,
    pub turn: bool,
    pub mark: Option<(Symbol, &'static str)>,
    pub task: Option<&'static str>,
}

const PLAIN: Mail = Mail {
    id: "",
    who: "",
    letters: "",
    address: "",
    personal: false,
    service: "Email",
    channel: None,
    time: "",
    subject: "",
    preview: "",
    body: &[],
    summary: "",
    draft: "",
    turn: true,
    mark: None,
    task: None,
};

pub const MAIL: [Mail; 9] = [
    Mail {
        id: "ship",
        who: "Maya Chen",
        letters: "MC",
        address: "maya@northstar.example",
        time: "9:14 AM",
        subject: "Can we ship on Friday?",
        preview: "I’m speaking to the customer at 3. How did the release checks go?",
        body: &[
            "Hi Alex,",
            "I’m speaking to the customer at 3 PM. Is the Storefront export ready for Friday, or should I hold off on confirming a date?",
            "Maya",
        ],
        draft: "Hi Maya,\n\n47 of 48 checks passed. I’ll confirm Friday after the last export check.\n\nAlex",
        mark: Some((Symbol::Tasks, "Task")),
        task: Some("Verify the Friday release"),
        ..PLAIN
    },
    Mail {
        id: "launch",
        who: "Maya Chen",
        letters: "MC",
        address: "maya@northstar.example",
        time: "9:12 AM",
        subject: "Storefront launch review",
        preview: "Could we get 30 minutes on the calendar tomorrow afternoon?",
        body: &[
            "Hey Alex,",
            "Could we get 30 minutes on the calendar tomorrow afternoon to review the Storefront launch? I’d like to check the CSV fix and agree on a release date.",
            "Can you include Leo from Product, too?",
            "Thanks,",
            "Maya",
        ],
        mark: Some((Symbol::Calendar2, "Meeting")),
        ..PLAIN
    },
    Mail {
        id: "slack",
        who: "Sofia Reed",
        letters: "SR",
        service: "Slack",
        channel: Some("#launch"),
        time: "9:10 AM",
        subject: "Which screen goes in the demo?",
        preview: "Can you confirm the welcome screen for the Friday demo?",
        body: &[
            "I’m recording the Friday walkthrough at noon. Should I show the new welcome screen or the current one?",
        ],
        summary: "Sofia needs a decision about the welcome screen before noon.",
        draft: "Please use the current screen for now. I’ll share the new version once we finish the review.",
        ..PLAIN
    },
    Mail {
        id: "jira",
        who: "Leo Santos",
        letters: "LS",
        service: "Jira",
        channel: Some("WEB-218"),
        time: "8:55 AM",
        subject: "Check the mobile export layout",
        preview: "Can you verify the download button on the smallest screen?",
        body: &[
            "The Download button wraps below the preview on narrow screens. Can you verify the Android layout before we close this issue?",
        ],
        summary: "Leo wants the Android download button checked before closing WEB-218.",
        draft: "I’ll check the download button on a narrow Android screen and add the result here.",
        ..PLAIN
    },
    Mail {
        id: "csv",
        who: "Leo Santos",
        letters: "LS",
        address: "leo@northstar.example",
        time: "8:47 AM",
        subject: "CSV export is off by one day",
        preview: "The Tokyo report still shows the previous date. Can we fix it before launch?",
        body: &[
            "Hi Alex,",
            "The Tokyo report still shows the previous date when I export to CSV. Berlin and New York look right.",
            "Can we fix it before launch? I can recheck the three reports this afternoon.",
            "Leo",
        ],
        summary: "Leo found the wrong date on the Tokyo report. The linked task has a fix ready for review.",
        mark: Some((Symbol::Tasks, "Task")),
        task: Some("Fix dates in CSV exports"),
        ..PLAIN
    },
    Mail {
        id: "dinner",
        who: "Avery Lin",
        letters: "AL",
        address: "avery@studio.example",
        personal: true,
        time: "8:19 AM",
        subject: "Dinner on Friday?",
        preview: "Juniper has a table free at seven. Should I reserve it?",
        body: &[
            "Morning Alex,",
            "Juniper has a table free at seven on Friday. Should I reserve it for the four of us? They have a new vegetarian menu.",
            "Avery",
        ],
        summary: "Avery is asking whether to reserve a table at Juniper at 7 PM on Friday.",
        draft: "Hi Avery, Friday at seven sounds great. Please count me in!",
        ..PLAIN
    },
    Mail {
        id: "copy",
        who: "Sofia Reed",
        letters: "SR",
        address: "sofia@northstar.example",
        time: "Yesterday",
        subject: "Updated onboarding copy",
        preview: "The new welcome screen is ready for a final look.",
        body: &[
            "Hey Alex,",
            "The new welcome screen is ready for a final look. I kept the first step short and moved the optional setup behind a link.",
            "Let me know if the headline feels right.",
            "Sofia",
        ],
        summary: "Sofia would like feedback on the new welcome screen headline.",
        turn: false,
        ..PLAIN
    },
    Mail {
        id: "access",
        who: "Jordan Ellis",
        letters: "JE",
        address: "jo@northstar.example",
        time: "Yesterday",
        subject: "Staging access is ready",
        preview: "The test team can now reach the staging environment.",
        body: &[
            "Hello Alex,",
            "The test team can now reach the staging environment. The sample storefront is ready for your next review.",
            "Jordan",
        ],
        summary: "Jordan has enabled access to staging for the test team.",
        turn: false,
        ..PLAIN
    },
    Mail {
        id: "metrics",
        who: "Mina Patel",
        letters: "MP",
        address: "mina@northstar.example",
        time: "Mon",
        subject: "Weekly product numbers",
        preview: "Mobile checkout completion improved this week.",
        body: &[
            "Morning,",
            "Mobile checkout completion improved by three points this week. I’ll walk through the report at our check-in.",
            "Mina",
        ],
        summary: "Mina will share the mobile checkout numbers at the next check-in.",
        turn: false,
        ..PLAIN
    },
];

impl Mail {
    pub fn account(&self, p: &Palette) -> Account {
        account(p, self.personal)
    }

    fn symbol(&self) -> Symbol {
        match self.service {
            "Slack" => Symbol::Slack,
            "Jira" => Symbol::Jira,
            _ => Symbol::Mail,
        }
    }

    fn face(&self) -> Face {
        Face::Person {
            letters: self.letters.into(),
            tone: sample::tone(self.letters),
        }
    }

    pub fn way(&self) -> togle_native_terminal::pages::route::Route {
        let (profile, tool) = match (self.personal, self.service) {
            (true, _) => ("personal-claude", "Gmail"),
            (false, "Email") => ("work-codex", "Outlook Mail"),
            (false, service) => ("work-codex", service),
        };
        route(profile, self.service, tool)
    }
}

pub fn account(p: &Palette, personal: bool) -> Account {
    Account {
        name: if personal { "Personal" } else { "Work" }.into(),
        color: sample::account(p, personal),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Checks {
    Now,
    Later,
    Watching,
    Complete,
    Stale,
}

/// What the page shows in one picture.
#[derive(Clone)]
pub struct Scene {
    pub open: &'static str,
    pub mailbox: Mailbox,
    pub account: usize,
    pub source: usize,
    pub read: &'static [&'static str],
    pub search: Option<&'static str>,
    pub snoozed: &'static [&'static str],
    pub handled: &'static [&'static str],
    /// The box for the reply is open and has this text.
    pub reply: Option<&'static str>,
    pub sent: &'static [&'static str],
    pub checks: Checks,
    /// The computer that runs the checks, when it is another one.
    pub host: Option<&'static str>,
    pub calendar: Option<Issue>,
    pub slot: usize,
    pub invited: bool,
    pub details: bool,
    pub trouble: bool,
    pub nobody: bool,
    pub geni: bool,
    pub reading: bool,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            open: "ship",
            mailbox: Mailbox::Priority,
            account: 0,
            source: 0,
            read: &[],
            search: None,
            snoozed: &[],
            handled: &[],
            reply: None,
            sent: &[],
            checks: Checks::Now,
            host: None,
            calendar: None,
            slot: 0,
            invited: false,
            details: false,
            trouble: false,
            nobody: false,
            geni: false,
            reading: true,
        }
    }
}

impl Scene {
    /// After someone pressed this message.
    pub fn read(open: &'static str) -> Self {
        let read = match open {
            "slack" => &["slack"][..],
            "jira" => &["jira"],
            "csv" => &["csv"],
            "dinner" => &["dinner"],
            "launch" => &["launch"],
            "ship" => &["ship"],
            _ => &[],
        };
        Self {
            open,
            read,
            ..Self::default()
        }
    }

    fn draft(&self, mail: &Mail) -> Option<&'static str> {
        self.reply
            .filter(|words| !words.is_empty() && mail.id == self.open)
    }

    fn row(&self, p: &Palette, mail: &Mail, lit: bool) -> Row {
        let draft = self.draft(mail);
        let words = match draft {
            Some(draft) => draft.split_whitespace().collect::<Vec<_>>().join(" "),
            None if self.sent.contains(&mail.id) => format!("You · {}", mail.draft),
            None => mail.preview.to_owned(),
        };
        let mark = if self.snoozed.contains(&mail.id) {
            Some((Symbol::Clock, "Tomorrow · 9 AM"))
        } else if self.handled.contains(&mail.id) {
            Some((Symbol::Check, "Handled"))
        } else {
            mail.mark
        };
        Row {
            key: mail.id.into(),
            face: mail.face(),
            name: mail.who.into(),
            time: mail.time.into(),
            unread: mail.turn && !self.read.contains(&mail.id),
            selected: lit && mail.id == self.open,
            subject: mail.subject.into(),
            draft: draft.is_some(),
            words,
            account: mail.account(p),
            source: Source {
                symbol: mail.symbol(),
                words: mail.channel.unwrap_or("Email").into(),
            },
            mark: mark.map(|(symbol, words)| (symbol, words.to_owned())),
        }
    }

    fn groups(&self, p: &Palette, lit: bool) -> Vec<Group> {
        let query = self.search.unwrap_or_default().to_lowercase();
        let found = |mail: &&Mail| {
            let words = [mail.subject, mail.preview, mail.who, mail.service];
            let text = words.join(" ") + &mail.body.join(" ");
            (self.account == 0 || (self.account == 2) == mail.personal)
                && (self.source == 0 || mail.service == ["", "Email", "Slack", "Jira"][self.source])
                && text.to_lowercase().contains(&query)
        };
        let gone = |mail: &Mail| self.snoozed.contains(&mail.id) || self.handled.contains(&mail.id);
        let watched = |mail: &Mail| mail.id == "ship" && self.checks == Checks::Watching;
        let waits =
            |mail: &Mail| self.sent.contains(&mail.id) || mail.id == "launch" && self.invited;
        let group = |title: &str, belongs: &dyn Fn(&Mail) -> bool| {
            let rows = MAIL.iter().filter(found).filter(|mail| belongs(mail));
            Group {
                title: title.into(),
                rows: rows.map(|mail| self.row(p, mail, lit)).collect(),
            }
        };
        let groups = match self.mailbox {
            Mailbox::Priority => vec![
                group("Your turn", &|mail| {
                    !gone(mail) && mail.turn && !watched(mail) && !waits(mail)
                }),
                group("Geni is watching", &|mail| {
                    !gone(mail) && watched(mail) && !waits(mail)
                }),
                group("Waiting on others", &|mail| !gone(mail) && waits(mail)),
                group("Worth knowing", &|mail| {
                    !gone(mail) && !mail.turn && !waits(mail)
                }),
            ],
            Mailbox::All => vec![group("All messages", &|_| true)],
            Mailbox::Later => vec![group("Snoozed", &|mail| self.snoozed.contains(&mail.id))],
            Mailbox::Handled => vec![group("Handled", &|mail| self.handled.contains(&mail.id))],
        };
        groups
            .into_iter()
            .filter(|group| !group.rows.is_empty())
            .collect()
    }

    fn card(&self, p: &Palette, mail: &Mail) -> Card {
        match mail.id {
            "ship" => {
                let complete = matches!(self.checks, Checks::Complete | Checks::Stale);
                let done = if complete { 48 } else { 47 };
                let words = match self.checks {
                    Checks::Later => waits_for_checks(self.host),
                    Checks::Now | Checks::Watching => {
                        "47 of 48 checks passed. I’ll confirm Friday after the last export check."
                            .into()
                    }
                    _ => {
                        "All 48 release checks passed, including the CSV export. This verifies staging. Production still needs confirmation."
                            .into()
                    }
                };
                Card::Release(Release {
                    result: format!("{done} of 48 checks passed"),
                    proof: "Staging · 3bf18a2".into(),
                    part: done as f32 / 48.,
                    state: if self.checks == Checks::Watching {
                        ReleaseState::Watching {
                            looked: Some("10:42 AM".into()),
                        }
                    } else {
                        ReleaseState::Ready {
                            timing: if self.checks == Checks::Later {
                                Timing::Later
                            } else {
                                Timing::Now
                            },
                            words,
                            take: TakeDraft::default()
                                .label(self.draft(mail).unwrap_or_default(), 0),
                        }
                    },
                    stale: self.checks == Checks::Stale,
                })
            }
            "launch" => Card::Times(times(p, self.calendar.as_ref(), self.slot, self.invited)),
            _ => Card::Said(Said {
                words: mail.summary.into(),
                task: mail.task.is_none().then_some(TaskLink::Make),
            }),
        }
    }

    fn message(&self, p: &Palette, mail: &Mail, place: usize, count: usize) -> Message {
        let mine = if mail.personal {
            ("alex.m@example.net", "Google")
        } else {
            ("alex@northstar.example", "Microsoft 365")
        };
        let line = match mail.channel {
            Some(channel) => Line::Channel(Source {
                symbol: mail.symbol(),
                words: format!("{} · {channel}", mail.service),
            }),
            None => Line::To {
                address: mine.0.into(),
                details: [("From", mail.address), ("To", mine.0), ("Mailbox", mine.1)]
                    .map(|(name, value)| (name.into(), value.into()))
                    .into(),
                open: self.details,
            },
        };
        let first = mail.who.split(' ').next().unwrap_or_default();
        let (target, to, hint) = match mail.channel {
            Some(channel) => {
                let target = if mail.service == "Jira" {
                    format!("Comment on {channel}")
                } else {
                    format!("Reply in {channel}")
                };
                (target.clone(), target.clone(), format!("{target}…"))
            }
            None => (
                format!("Reply to {}", mail.who),
                format!("To {}", mail.who),
                format!("Reply to {first}…"),
            ),
        };
        Message {
            place,
            count,
            subject: mail.subject.into(),
            account: mail.account(p),
            // Geni wrote the draft, so there is a conversation about it.
            thread: Some(self.reply.is_some_and(|reply| !reply.is_empty())),
            face: mail.face(),
            name: mail.who.into(),
            time: mail.time.into(),
            line,
            text: mail.body.iter().map(|words| (*words).to_owned()).collect(),
            signed: mail.channel.is_none(),
            notices: Vec::new(),
            card: Some(self.card(p, mail)),
            note: None,
            reply: Some(Reply {
                target,
                to,
                hint,
                review: if mail.service == "Jira" {
                    "Review comment"
                } else {
                    "Review reply"
                }
                .into(),
                open: self.reply.is_some(),
                drafting: Drafting::Ready,
            }),
            snoozed: Some(self.snoozed.contains(&mail.id)),
            handled: Some(self.handled.contains(&mail.id)),
            // The card of the other messages has the button.
            task: match mail.task {
                Some(title) => Some(TaskLink::Open(title.into())),
                None => (mail.id == "launch").then_some(TaskLink::Make),
            },
        }
    }

    pub fn page(&self, p: &Palette, window: Vec2, narrow: bool, phone: bool) -> Inbox {
        let mut groups = self.groups(p, !narrow || self.reading);
        if self.nobody {
            groups.clear();
        }
        let order = groups.iter().flat_map(|group| &group.rows);
        let order = order.map(|row| row.key.clone()).collect::<Vec<_>>();
        let place = order.iter().position(|key| key == self.open);
        let detail = match place {
            Some(place) => {
                let mail = MAIL.iter().find(|mail| mail.id == self.open).unwrap();
                Detail::Message(Box::new(self.message(p, mail, place, order.len())))
            }
            None => Detail::Nothing(Nothing {
                title: if self.search.is_some() {
                    "No matches"
                } else {
                    "Nothing to show"
                }
                .into(),
                words: "Choose another view or search all messages.".into(),
                offer: None,
            }),
        };
        let (title, words) = match self.mailbox {
            _ if self.search.is_some() => ("No messages found", "Try a different word or account."),
            Mailbox::Later => ("Nothing snoozed", "Other conversations are still in All."),
            Mailbox::Handled => (
                "Nothing handled yet",
                "Other conversations are still in All.",
            ),
            _ => ("You’re caught up", "Other conversations are still in All."),
        };
        let nothing = groups.is_empty().then(|| Nothing {
            title: title.into(),
            words: words.into(),
            offer: Some(("See all messages".into(), InboxAction::ShowAll)),
        });
        let trouble = if self.trouble {
            vec![
                "Work · Email · MCP needs attention".to_owned(),
                "Personal · Email, Slack, Jira · Studio PC is offline".to_owned(),
            ]
        } else {
            Vec::new()
        };
        Inbox {
            narrow,
            phone,
            geni: self.geni,
            window,
            reading: self.reading,
            list: List {
                searching: self.search.is_some(),
                managing: self.geni,
                accounts: Filter {
                    options: ["All accounts", "Work", "Personal"].map(Into::into).into(),
                    chosen: self.account,
                },
                sources: Filter {
                    options: ["All sources", "Email", "Slack", "Jira"]
                        .map(Into::into)
                        .into(),
                    chosen: self.source,
                },
                mailbox: self.mailbox,
                compose: true,
                trouble,
                recovery: Vec::new(),
                groups,
                nothing,
                nobody: self.nobody.then(|| Connect {
                    what: "inbox".into(),
                    why: None,
                    list: (
                        "Connect your inbox".into(),
                        "Choose an account for your tools.".into(),
                    ),
                    recover: Vec::new(),
                }),
                summary: !self.nobody,
            },
            detail,
        }
    }
}

/// The times for the review of the launch.
pub fn times(p: &Palette, issue: Option<&Issue>, slot: usize, invited: bool) -> Times {
    let _ = p;
    if invited {
        return Times {
            hint: String::new(),
            state: TimesState::Sent {
                title: "Invite sent in preview".into(),
                words: "Wed, Sep 16 · 2:00 – 2:30 PM".into(),
            },
        };
    }
    if let Some(issue) = issue {
        let title = match issue {
            Issue::Missing => "Tool setup required",
            Issue::Offline => "Remote PC is offline",
            _ => "Connection expired",
        };
        return Times {
            hint: "From this email".into(),
            state: TimesState::Blocked {
                title: title.into(),
                words:
                    "Reconnect your Work calendar to check availability. Maya’s request stays here."
                        .into(),
                fix: "Check calendar".into(),
            },
        };
    }
    Times {
        hint: "Calendar".into(),
        state: TimesState::Offered {
            title: "Available tomorrow afternoon".into(),
            when: ["Wednesday, Sep 16", "30 min", "Berlin time"]
                .map(Into::into)
                .into(),
            problems: Vec::new(),
            slots: ["2:00 – 2:30 PM", "4:00 – 4:30 PM"].map(Into::into).into(),
            chosen: Some(slot),
            people: ["MC", "LS", "AM"]
                .map(|who| (who.to_owned(), sample::tone(who)))
                .into(),
        },
    }
}
