//! Only typed host results can create these controls. Every proposed change
//! opens a separate review. Reading a page never applies a proposal.
use super::{Data, Density, Go, Insight, Open, Page, Press, Show, Wish, review};
use crate::ui::{
    age,
    assistant::goals,
    page::{Card, Field, Item, SmallStyle, Words, actions, heading, section, small_button},
    title_without_provider,
};
use egui::Ui;
use std::time::{SystemTime, UNIX_EPOCH};
use togle_session::{
    geni_work::{Detail, Overview},
    goals::{GoalSession, SessionUpdate},
};

impl Open {
    pub(super) fn reading(&self, data: &Data<'_>) -> bool {
        self.problem.is_none()
            && match &self.page {
                Page::Session { detail, .. } => detail.is_none(),
                Page::Sessions { .. } => data.sessions.is_none(),
                Page::Wish(_) => true,
                Page::Review(_) => false,
                _ => data.problem.is_none() && data.overview.is_none_or(|o| o.checking),
            }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        data: &Data<'_>,
        enabled: bool,
        seen: &mut Vec<String>,
    ) -> Option<Press> {
        if let Some(problem) = &self.problem {
            review::warn(ui, density, problem);
        }
        match &mut self.page {
            Page::Wish(wish) => {
                if self.problem.is_some() {
                    small_button(
                        ui,
                        density,
                        "Prepare another review",
                        SmallStyle::Plain,
                        enabled,
                    )
                    .clicked()
                    .then(|| Press::Again(wish.clone()))
                } else {
                    Words::Note.show(ui, density, "Preparing the review…");
                    None
                }
            }
            Page::Review(form) => form.show(ui, density, data),
            Page::Sessions { search } => {
                heading(ui, density, "Agent sessions", None);
                Field::search("Find sessions", "Agent, project or device")
                    .show(ui, density, search);
                missing(ui, density, data.missing);
                let rows = data.sessions?;
                sessions(ui, density, rows, search, data.host)
            }
            Page::Session { detail, .. } => {
                let detail = detail.as_deref()?;
                let enabled = enabled && self.problem.is_none();
                ui.add_enabled_ui(enabled, |ui| session(ui, density, detail))
                    .inner
            }
            page => {
                if let Some(problem) = data.problem {
                    review::warn(ui, density, problem);
                }
                let overview = data.overview?;
                missing(ui, density, &overview.missing);
                match page {
                    Page::Activity => activity(ui, density, overview),
                    Page::Decisions => decisions(ui, density, overview, seen),
                    Page::Insight(id) => {
                        if let Some(row) = overview.insights.iter().find(|row| row.id == *id) {
                            seen.push(row.id.clone());
                            insight(ui, density, row, data.host)
                        } else {
                            Words::Note.show(ui, density, "This decision is no longer waiting.");
                            None
                        }
                    }
                    _ => None,
                }
            }
        }
    }
}

fn missing(ui: &mut Ui, density: Density, names: &[String]) {
    if !names.is_empty() {
        Words::Note.show(ui, density, format!("No reply from {}", names.join(", ")));
    }
}

fn when(at: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    age(at, now.as_millis() as u64)
}

fn activity(ui: &mut Ui, density: Density, overview: &Overview) -> Option<Press> {
    heading(ui, density, "Activity", None);
    let mut pressed = None;
    if !overview.runs.is_empty() {
        section(ui, density, "Running now", None);
        for run in &overview.runs {
            if let Some(target) = &run.session {
                if Item::new(&run.title, &run.detail)
                    .show(ui, density, true)
                    .clicked()
                {
                    pressed = Some(Press::Open(Page::Session {
                        target: target.clone(),
                        detail: None,
                    }));
                }
            } else {
                Words::Title.show(ui, density, &run.title);
                Words::Note.show(ui, density, &run.detail);
            }
        }
    }
    section(ui, density, "Recent activity", None);
    if overview.activity.is_empty() {
        Words::Note.show(
            ui,
            density,
            "Completed actions and agent reports will appear here.",
        );
    }
    for entry in &overview.activity {
        let link = entry
            .session
            .clone()
            .map(|target| Show::Session { target })
            .or_else(|| entry.show.clone());
        let summary = format!("{} · {}", entry.label, when(entry.at));
        Card::Plain.show(ui, density, |ui| {
            Words::Title.show(ui, density, summary);
            Words::Body.show(ui, density, &entry.detail);
            if let Some(link) = link
                && small_button(ui, density, "View", SmallStyle::Quiet, true).clicked()
            {
                pressed = Some(Press::Go(Go::Show(link)));
            }
        });
    }
    pressed
}

fn decisions(
    ui: &mut Ui,
    density: Density,
    overview: &Overview,
    seen: &mut Vec<String>,
) -> Option<Press> {
    heading(ui, density, "Decisions", None);
    if !overview.headline.is_empty() {
        Words::Title.show(ui, density, &overview.headline);
    }
    if !overview.caption.is_empty() {
        Words::Note.show(ui, density, &overview.caption);
    }
    if overview.insights.is_empty() && !overview.checking {
        Words::Note.show(ui, density, "No decisions waiting.");
    }
    let mut pressed = None;
    for row in &overview.insights {
        let response = ui
            .push_id(&row.id, |ui| {
                Card::Plain.show(ui, density, |ui| {
                    let kind = if row.urgent() {
                        Words::Title
                    } else {
                        Words::Small
                    };
                    kind.show(ui, density, row.kind.words());
                    Words::Title.show(ui, density, &row.title);
                    Words::Body.show(ui, density, &row.detail);
                    let details = row.wish.is_some()
                        || row.sources.len() > 1
                        || row.later.is_some()
                        || row.action.trim().is_empty();
                    let label = if details { "View details" } else { &row.action };
                    actions(ui, density, |ui| {
                        if small_button(ui, density, label, SmallStyle::Main, true).clicked() {
                            pressed = Some(if details {
                                Press::Open(Page::Insight(row.id.clone()))
                            } else {
                                act(row)
                            });
                        }
                        if small_button(ui, density, "Dismiss", SmallStyle::Quiet, true).clicked() {
                            pressed = Some(Press::Dismiss(row.id.clone()));
                        }
                    });
                })
            })
            .response;
        if row.unread && ui.is_rect_visible(response.rect) {
            seen.push(row.id.clone());
        }
    }
    pressed
}

fn insight(ui: &mut Ui, density: Density, row: &Insight, host: &str) -> Option<Press> {
    heading(ui, density, &row.title, None);
    Words::Body.show(ui, density, &row.detail);
    let mut pressed = None;
    for source in &row.sources {
        if source_row(ui, density, source, host, source.state.label()) {
            pressed = Some(detail(source));
        }
    }
    actions(ui, density, |ui| {
        if (row.wish.is_some() || row.show.is_some())
            && small_button(ui, density, &row.action, SmallStyle::Main, true).clicked()
        {
            pressed = Some(act(row));
        }
        if let Some(later) = &row.later
            && small_button(ui, density, &later.label, SmallStyle::Plain, true).clicked()
        {
            pressed = Some(Press::Wish(later.wish.clone()));
        }
        if small_button(ui, density, "Dismiss", SmallStyle::Quiet, true).clicked() {
            pressed = Some(Press::Dismiss(row.id.clone()));
        }
    });
    pressed
}

pub(super) fn act(insight: &Insight) -> Press {
    if let Some(wish) = &insight.wish {
        Press::Wish(wish.clone())
    } else if let Some(show) = &insight.show {
        Press::Go(Go::Show(show.clone()))
    } else if let [row] = insight.sources.as_slice() {
        detail(row)
    } else {
        Press::Open(Page::Insight(insight.id.clone()))
    }
}

fn source_row(ui: &mut Ui, density: Density, row: &GoalSession, host: &str, status: &str) -> bool {
    let title = title_without_provider(&row.title, Some(row.agent));
    let about = format!("{} · {status}", goals::runs_on(row, title, host));
    let item = Item::new(title, &about);
    let item = if density == Density::Touch {
        item.agent(row.agent)
    } else {
        item.state(goals::color(ui, row.state))
    };
    ui.push_id((row.target.key(), &row.target.version), |ui| {
        item.show(ui, density, true)
    })
    .inner
    .clicked()
}

fn detail(row: &GoalSession) -> Press {
    Press::Open(Page::Session {
        target: row.target.clone(),
        detail: None,
    })
}

fn sessions(
    ui: &mut Ui,
    density: Density,
    rows: &[SessionUpdate],
    search: &str,
    host: &str,
) -> Option<Press> {
    let mut pressed = None;
    let mut count = 0;
    for row in rows {
        let session = &row.session;
        let title = title_without_provider(&session.title, Some(session.agent));
        if !goals::matches(session, host, title, search) {
            continue;
        }
        count += 1;
        let status = row.marks.as_ref().map_or_else(
            || session.state.label(),
            |marks| marks.status(session.state),
        );
        if source_row(ui, density, session, host, status) {
            pressed = Some(detail(session));
        }
    }
    if count == 0 {
        let text = if search.trim().is_empty() {
            "No sessions to show."
        } else {
            "No matching sessions."
        };
        Words::Note.show(ui, density, text);
    }
    pressed
}

fn session(ui: &mut Ui, density: Density, detail: &Detail) -> Option<Press> {
    let row = &detail.session;
    let target = &row.target;
    let title = title_without_provider(&row.title, Some(row.agent));
    let marks = &detail.marks;
    let key = (&target.version, target.key(), &marks.turn);
    ui.push_id(key, |ui| {
        let open = (!marks.resting).then_some(("Open agent", true));
        let mut pressed =
            heading(ui, density, title, open).then(|| Press::Go(Go::Session(target.clone())));
        let runner = goals::runs_on(row, title, &detail.host);
        let account = marks
            .account
            .as_ref()
            .map_or(String::new(), |account| format!(" · {account}"));
        Words::Note.show(
            ui,
            density,
            format!("{runner}{account} · {}", marks.status(row.state)),
        );
        if let Some(open) = questions(ui, density, detail) {
            pressed = Some(open);
        }
        actions(ui, density, |ui| {
            if marks.takes
                && small_button(ui, density, "Write a message", SmallStyle::Main, true).clicked()
            {
                pressed = Some(Press::Wish(Wish::Message {
                    target: target.clone(),
                }));
            }
            if marks.can_stop
                && small_button(ui, density, "Stop turn", SmallStyle::Danger, true).clicked()
            {
                pressed = Some(Press::Wish(Wish::Stop {
                    target: target.clone(),
                    keep: None,
                }));
            }
            if let Some(enabled) = marks.yolo {
                let label = if enabled {
                    "Turn off auto-approval"
                } else {
                    "Review auto-approval"
                };
                if small_button(ui, density, label, SmallStyle::Quiet, true).clicked() {
                    pressed = Some(Press::Wish(Wish::Yolo {
                        target: target.clone(),
                        enabled: !enabled,
                    }));
                }
            }
        });
        if !detail.queue.is_empty() {
            section(ui, density, "Queued messages", None);
            for text in &detail.queue {
                Words::Body.show(ui, density, text);
            }
        }
        if !detail.messages.is_empty() {
            section(ui, density, "Latest messages", None);
            for line in &detail.messages {
                Words::Small.show(
                    ui,
                    density,
                    if line.user { "You" } else { row.agent.label() },
                );
                Words::Body.show(ui, density, &line.text);
            }
        }
        pressed
    })
    .inner
}

fn questions(ui: &mut Ui, density: Density, detail: &Detail) -> Option<Press> {
    let mut pressed = None;
    for open in &detail.marks.open {
        let target = &detail.session.target;
        let request = &open.id;
        ui.push_id(request, |ui| {
            Card::Plain.show(ui, density, |ui| {
                let title = if open.question {
                    "Waiting for an answer"
                } else {
                    "Waiting for approval"
                };
                Words::Title.show(ui, density, title);
                if let Some(folder) = &open.folder {
                    Words::Note.show(ui, density, folder);
                }
                review::exact(ui, density, &open.text, !open.question);
                if let Some(warning) = open.danger() {
                    review::warn(ui, density, warning);
                }
                actions(ui, density, |ui| {
                    for (index, label) in open.choices.iter().enumerate() {
                        if small_button(ui, density, label, SmallStyle::Plain, true).clicked() {
                            pressed = Some(Press::Wish(Wish::Reply {
                                target: target.clone(),
                                request: request.clone(),
                                choice: Some(index),
                            }));
                        }
                    }
                    if open.free
                        && small_button(ui, density, "Write an answer", SmallStyle::Main, true)
                            .clicked()
                    {
                        pressed = Some(Press::Wish(Wish::Reply {
                            target: target.clone(),
                            request: request.clone(),
                            choice: None,
                        }));
                    }
                    for (available, allow, label) in [
                        (open.approve, true, "Review approval"),
                        (open.refuse, false, "Review refusal"),
                    ] {
                        if available
                            && small_button(ui, density, label, SmallStyle::Plain, true).clicked()
                        {
                            pressed = Some(Press::Wish(Wish::Decide {
                                target: target.clone(),
                                request: request.clone(),
                                allow,
                            }));
                        }
                    }
                });
            })
        });
    }
    pressed
}
