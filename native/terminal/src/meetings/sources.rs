//! The dialog with what a brief is made from. Someone chooses a source
//! together with the summary that they see.
use super::{Around, Dialog, Preparation, agenda::Key, changes::Then, detail::Preparer, page};
use crate::launcher::refresh::Course;
use eframe::egui;
use std::{collections::BTreeSet, io};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::calendar::{Source, SourceGroup, Sources, SourcesAction, sources},
    theme::palette,
    view,
};
use togle_session::{
    Action, MeetingSource, MeetingSourceId, Reply,
    planner::{
        PlannerCommand, PlannerResult,
        sources::{ReviewedSource, SourceChoice, SourceKind, SourceList, limit},
    },
};

pub(super) struct Choice {
    pub meeting: u64,
    version: u64,
    choices: Vec<SourceChoice>,
    selected: BTreeSet<MeetingSourceId>,
    /// The host takes the summaries together with their versions.
    reviewed: bool,
    pub problem: Option<String>,
}

/// The sources of a meeting that the host still looks up.
pub(super) struct Loads {
    meeting: u64,
    version: u64,
    read: Course<io::Result<Reply>>,
}

impl Choice {
    fn of(list: SourceList) -> Self {
        Self {
            meeting: list.meeting,
            version: list.version,
            choices: list.choices,
            selected: list.selected.into_iter().collect(),
            reviewed: true,
            problem: None,
        }
    }

    fn takes(&self, id: &MeetingSourceId) -> bool {
        let chosen = self.choices.iter();
        let chosen = chosen.filter(|one| one.id == *id || self.selected.contains(&one.id));
        limit(chosen.map(|one| one.kind)).is_none()
    }

    fn groups(&self) -> Vec<SourceGroup> {
        let group = |kind: SourceKind| {
            let rows = self.choices.iter().enumerate();
            let rows = rows.filter(|(_, one)| one.kind == kind);
            let sources: Vec<_> = rows
                .map(|(at, one)| {
                    let chosen = self.selected.contains(&one.id);
                    Source {
                        at,
                        title: one.title.clone(),
                        detail: one.detail.clone(),
                        text: one.summary.clone(),
                        chosen,
                        enabled: chosen || self.takes(&one.id),
                    }
                })
                .collect();
            let title = match kind {
                SourceKind::Coding => "Sessions",
                kind => kind.label(),
            };
            (!sources.is_empty()).then(|| SourceGroup {
                title: title.to_owned(),
                sources,
            })
        };
        // Mail comes first, as in the design of the page.
        let order = [
            SourceKind::Email,
            SourceKind::Coding,
            SourceKind::Slack,
            SourceKind::Jira,
            SourceKind::Github,
        ];
        order.into_iter().filter_map(group).collect()
    }
}

/// What an older host knows about a source.
fn plain(source: MeetingSource) -> SourceChoice {
    let kind = match source.id {
        MeetingSourceId::Agent(_) => SourceKind::Coding,
        MeetingSourceId::Inbox(_) => SourceKind::Email,
    };
    SourceChoice {
        id: source.id,
        kind,
        provider: None,
        title: source.label,
        detail: String::new(),
        summary: String::new(),
        at: 0,
        version: String::new(),
    }
}

impl Preparation {
    /// Asks for the sources once. The dialog opens when they are there.
    pub(super) fn open_sources(&mut self, client: &mut Client, id: u64) {
        if self.loads_sources(id) {
            return;
        }
        let Some(version) = self.meeting(id).map(|meeting| meeting.version) else {
            return;
        };
        let action = if self.able.planner {
            let command = PlannerCommand::Sources { id };
            Action::Planner { command }
        } else {
            Action::MeetingSources
        };
        self.error = None;
        self.loads = Some(Loads {
            meeting: id,
            version,
            read: Course::read(client, move |host| host.call(action)),
        });
    }

    pub(super) fn loads_sources(&self, id: u64) -> bool {
        self.loads.as_ref().is_some_and(|one| one.meeting == id)
    }

    /// The dialog with the sources of this meeting is open.
    pub(super) fn chooses(&self, id: u64) -> bool {
        matches!(&self.dialog, Some(Dialog::Sources(choice)) if choice.meeting == id)
    }

    /// Opens the dialog, unless someone went on to something else.
    pub(super) fn settle_sources(&mut self, client: &Client) {
        let Some(loads) = &self.loads else { return };
        let Some(end) = loads.read.take(client) else {
            return;
        };
        let (id, version) = (loads.meeting, loads.version);
        self.loads = None;
        if self.selected != Some(id) || self.dialog.is_some() {
            return;
        }
        let Some(meeting) = self.meeting(id) else {
            return;
        };
        let selected = || meeting.sources.iter().map(|source| source.id.clone());
        let choice = match end.and_then(|end| end) {
            Ok(Reply::Planner(PlannerResult::Sources(list))) => Ok(Choice::of(list)),
            Ok(Reply::MeetingSources(sources)) => Ok(Choice {
                meeting: id,
                version,
                selected: selected().collect(),
                choices: sources.into_iter().map(plain).collect(),
                reviewed: false,
                problem: None,
            }),
            Ok(Reply::Error(error)) => Err(error),
            _ => Err("Could not load the sources for this meeting.".to_owned()),
        };
        match choice {
            Ok(choice) => self.dialog = Some(Dialog::Sources(choice)),
            Err(error) => self.error = Some(error),
        }
    }

    /// Returns whether the dialog stays.
    pub(super) fn show_sources(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        around: &Around<'_>,
        rows: &[super::agenda::Entry],
        choice: &mut Choice,
    ) -> bool {
        let mut meetings = self.meetings.iter();
        let Some(meeting) = meetings.find(|meeting| meeting.id == choice.meeting) else {
            return false;
        };
        let p = palette(&ctx.style().visuals);
        let entry = rows.iter().find(|entry| entry.saved() == Some(meeting.id));
        let name = entry.map_or("Togle", |entry| entry.account.as_str());
        let able = !matches!(self.preparer(around, Some(meeting)), Preparer::Nobody(_));
        // The answer to this very change can be behind a list that has it.
        let saves = self.changing(meeting.id);
        let changed = meeting.version != choice.version && !saves;
        let problem = choice.problem.clone().or_else(|| {
            let words =
                "The event or its calendar connection changed. Reopen it to review the sources.";
            changed.then(|| words.to_owned())
        });
        let text = if choice.choices.is_empty() {
            "The invitation is always included. Run an agent or check an inbox to add more."
        } else {
            "The invitation is always included. Choose any extra context for your private brief."
        };
        let mut groups = choice.groups();
        for source in groups.iter_mut().flat_map(|group| &mut group.sources) {
            source.enabled &= !saves;
        }
        let page = Sources {
            account: page::account(p, name),
            title: meeting.title.clone(),
            text: text.into(),
            groups,
            note: "Sources stay on this computer. Review the new brief before you share it. Guests receive nothing.".into(),
            ready: problem.is_none() && !saves && self.preparing(meeting.id).is_none(),
            problem,
            save: match able {
                _ if saves => "Saving…",
                true => "Update brief",
                false => "Save sources",
            }
            .into(),
        };
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = egui::Id::new("meeting-sources");
        let seen = view::dialog(ctx, id, narrow, sources(p, &page, app));
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                // What is on its way goes on.
                SourcesAction::Close => return false,
                SourcesAction::Toggle(at) => {
                    if let Some(one) = choice.choices.get(at)
                        && !choice.selected.remove(&one.id)
                    {
                        choice.selected.insert(one.id.clone());
                    }
                }
                SourcesAction::Save => self.save_sources(client, choice, able),
            }
        }
        true
    }

    /// The dialog closes once they are saved. With `prepares` a new brief
    /// follows.
    fn save_sources(&mut self, client: &mut Client, choice: &Choice, prepares: bool) {
        let chosen = choice.choices.iter();
        let chosen = chosen.filter(|one| choice.selected.contains(&one.id));
        let (id, version) = (choice.meeting, choice.version);
        let action = if choice.reviewed {
            let sources = chosen.map(|one| ReviewedSource {
                id: one.id.clone(),
                version: one.version.clone(),
            });
            Action::Planner {
                command: PlannerCommand::Select {
                    id,
                    version,
                    sources: sources.collect(),
                },
            }
        } else {
            Action::SetMeetingSources {
                id,
                version,
                sources: chosen.map(|one| one.id.clone()).collect(),
            }
        };
        let then = Then::Sources { prepares };
        self.send_change(client, Key::Saved(id), then, move |host| host.call(action));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(id: u64, kind: SourceKind) -> SourceChoice {
        SourceChoice {
            kind,
            title: format!("Source {id}"),
            summary: "What it said".into(),
            ..plain(MeetingSource {
                id: if kind == SourceKind::Coding {
                    MeetingSourceId::Agent(id)
                } else {
                    MeetingSourceId::Inbox(id)
                },
                label: String::new(),
            })
        }
    }

    #[test]
    fn mail_stands_first_and_a_full_choice_takes_no_more() {
        let mut choices: Vec<_> = (0..13).map(|id| choice(id, SourceKind::Coding)).collect();
        choices.push(choice(20, SourceKind::Email));
        let selected = choices[..12].iter().map(|one| one.id.clone()).collect();
        let list = Choice {
            meeting: 7,
            version: 1,
            choices,
            selected,
            reviewed: true,
            problem: None,
        };
        let groups = list.groups();
        let titles: Vec<_> = groups.iter().map(|group| group.title.as_str()).collect();
        assert_eq!(titles, ["Email", "Sessions"]);
        // The number of a row is its place among all sources.
        assert_eq!(groups[0].sources[0].at, 13);
        assert!(groups[0].sources[0].enabled);
        let sessions = &groups[1].sources;
        assert!(sessions[..12].iter().all(|row| row.chosen && row.enabled));
        assert!(!sessions[12].chosen && !sessions[12].enabled);
    }
}
