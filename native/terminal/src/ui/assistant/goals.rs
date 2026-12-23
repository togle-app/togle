//! One goal editor and plan reviewer for the desktop and its paired phone.
//! Keep model output and private local drafts separate from Geni history.
use super::super::Density;
use std::time::{Duration, Instant};
use togle_session::goals::{
    CHANGED, GoalCommand as Request, GoalResult as Reply, GoalTarget, GoalView, Handoff,
};

mod card;
mod editor;
mod picker;
mod progress;
mod review;
mod sessions;
mod view;
use editor::Editor;
pub use progress::updates_command;
use sessions::Browser;
pub use sessions::SessionLocation;
pub(super) use sessions::{color, matches, runs_on};
#[cfg(test)]
mod tests;

#[derive(Default, PartialEq, Eq)]
enum Screen {
    #[default]
    Home,
    Edit,
    Sessions,
    Updates,
    Plan,
}

struct Proposal {
    original: String,
    draft: Handoff,
}

struct Plan {
    ticket: String,
    summary: Option<String>,
    suggestions: Vec<Proposal>,
    sent: Vec<GoalTarget>,
}

impl Plan {
    fn dirty(&self) -> bool {
        self.suggestions
            .iter()
            .any(|item| item.original != item.draft.text)
    }
}

#[derive(Default)]
pub struct Goals {
    available: bool,
    screen: Screen,
    browser: Browser,
    location: Option<SessionLocation>,
    view: Option<GoalView>,
    editor: Option<Editor>,
    initial: Option<String>,
    plan: Option<Plan>,
    recovered: Vec<String>,
    confirm_discard: bool,
    queued: Option<Request>,
    loading: Option<Request>,
    checking: Option<String>,
    discover: bool,
    checked: Option<Instant>,
    plan_after_save: bool,
    problem: Option<String>,
}

pub use togle_session::geni_workspace::commands::goal_command;
impl Goals {
    pub fn available(&self) -> bool {
        self.available
    }

    pub fn configure(&mut self, enabled: bool) {
        if !enabled {
            *self = Self::default();
        }
        self.available = enabled;
    }

    pub fn shown(&self) -> bool {
        self.screen != Screen::Home
    }

    pub fn waiting_for_plan(&self) -> bool {
        self.queued.is_none()
            && self
                .plan
                .as_ref()
                .is_some_and(|plan| plan.summary.is_none())
    }

    pub fn dirty(&self) -> bool {
        self.reload_reason().is_some()
    }

    pub fn reload_reason(&self) -> Option<&'static str> {
        if self.queued.as_ref().is_some_and(Request::writes)
            || self.loading.as_ref().is_some_and(Request::writes)
        {
            Some("Wait for the goal update")
        } else if self.initial.as_ref().is_some_and(|title| !title.is_empty())
            || self.editor.as_ref().is_some_and(Editor::dirty)
        {
            Some("Save the goal or go back")
        } else if !self.recovered.is_empty() {
            Some("Copy or discard the unsent goal messages")
        } else if self.plan.as_ref().is_some_and(Plan::dirty) {
            Some("Send or reset the edited goal message")
        } else {
            None
        }
    }

    pub fn reveal_edit(&mut self) {
        if self.editor.as_ref().is_some_and(Editor::dirty)
            || self.initial.as_ref().is_some_and(|title| !title.is_empty())
        {
            self.screen = Screen::Edit;
        } else if !self.recovered.is_empty() || self.plan.as_ref().is_some_and(Plan::dirty) {
            self.screen = Screen::Plan;
        } else if !self.dirty() && !self.waiting_for_plan() {
            self.close();
        }
    }

    pub fn interrupt(&mut self) {
        self.checking = None;
        self.browser.rows = None;
        self.location = None;
        let request = self.loading.take();
        if matches!(request, Some(Request::Send { .. })) {
            self.retire_plan();
        }
        let writing = request.is_some_and(|command| command.writes());
        self.queued = None;
        self.checked = None;
        self.plan_after_save = false;
        if writing {
            self.problem = Some(
                "Connection interrupted. Check the current goal and Chat before retrying.".into(),
            );
        }
    }

    pub fn updates(&mut self, query: &str) {
        self.browser = Browser::new(query);
        self.location = None;
        self.screen = Screen::Updates;
        self.problem = None;
        self.checked = None;
        self.queued = Some(Request::Updates);
    }

    pub fn take_location(&mut self) -> Option<SessionLocation> {
        let location = self.location.take()?;
        self.close();
        Some(location)
    }

    fn still_listed(&self, target: &GoalTarget, at: Option<&str>) -> bool {
        match (&self.screen, at) {
            (Screen::Sessions, Some(at)) => self.view.as_ref().is_some_and(|view| {
                view.at == at && view.linked.contains(target) && view.session(target).is_some()
            }),
            (Screen::Updates, None) => self
                .browser
                .rows
                .as_ref()
                .is_some_and(|rows| rows.iter().any(|row| row.session.target == *target)),
            _ => false,
        }
    }

    pub fn open(&mut self, initial: &str) {
        self.screen = Screen::Edit;
        self.discover = false;
        self.problem = None;
        self.initial = Some(initial.to_owned());
        self.editor = None;
        self.checked = None;
        if !matches!(self.loading, Some(Request::View)) {
            self.queued = Some(Request::View);
        }
    }

    /// Closes the page. The plan and unsent messages stay for later.
    pub fn close(&mut self) {
        self.discover = false;
        self.confirm_discard = false;
        self.screen = Screen::Home;
        self.browser = Browser::default();
        self.location = None;
        self.problem = None;
        self.initial = None;
        self.editor = None;
        self.queued = None;
        self.plan_after_save = false;
        self.checked = None;
    }

    fn start_plan(&mut self) {
        if self.review_blocked() {
            self.screen = Screen::Plan;
            self.problem = Some("Review your edits before making a new plan.".into());
            return;
        }
        if let Some(view) = &self.view
            && view.can_plan
            && !view.linked.is_empty()
        {
            self.screen = Screen::Plan;
            self.problem = None;
            self.plan = None;
            self.queued = Some(Request::Plan {
                at: view.at.clone(),
            });
        }
    }

    pub fn take_request(&mut self, refresh: bool) -> Option<Request> {
        if !self.available || self.location.is_some() {
            return None;
        }
        if self.loading.is_some() {
            if self
                .checked
                .is_some_and(|at| at.elapsed() < Duration::from_millis(250))
            {
                return None;
            }
            return self
                .checking
                .take()
                .map(|ticket| Request::Resolve { ticket });
        }
        let command = if let Some(command) = self.queued.take() {
            command
        } else {
            if !refresh {
                return None;
            }
            let elapsed = self.checked.map_or(Duration::MAX, |last| last.elapsed());
            if let Some(plan) = &self.plan
                && plan.summary.is_none()
            {
                if elapsed < Duration::from_millis(700) {
                    return None;
                }
                Request::Poll {
                    at: self.view.as_ref()?.at.clone(),
                    ticket: plan.ticket.clone(),
                }
            } else if self.screen == Screen::Updates {
                if elapsed < Duration::from_secs(4) {
                    return None;
                }
                Request::Updates
            } else {
                let seconds = if self.shown()
                    || self.view.as_ref().is_some_and(|view| view.title.is_some())
                {
                    6
                } else {
                    20
                };
                if elapsed < Duration::from_secs(seconds) {
                    return None;
                }
                if self.screen == Screen::Edit && self.discover {
                    Request::Discover
                } else {
                    Request::View
                }
            }
        };
        if let Request::Open { target, at } = &command
            && !self.still_listed(target, at.as_deref())
        {
            self.problem = Some(CHANGED.into());
            return None;
        }
        // A tap may have queued while the previous read was in flight.
        // A new status, draft or permission must not silently redirect it.
        if let Request::Send {
            ticket,
            at,
            target,
            text,
        } = &command
            && !self.reviewed(ticket, at, target, text)
        {
            self.problem = Some(CHANGED.into());
            return None;
        }
        self.loading = Some(command.clone());
        Some(command)
    }

    pub fn receive(&mut self, reply: Reply) {
        let Some(request) = self.loading.take() else {
            return;
        };
        self.checked = Some(Instant::now());
        if let Reply::Checking { ticket } = reply {
            if ticket.len() != 32 || !ticket.bytes().all(|c| c.is_ascii_hexdigit()) {
                self.loading = Some(request);
                self.failed(CHANGED.into());
                return;
            }
            self.loading = Some(request);
            self.checking = Some(ticket);
            return;
        }
        self.checking = None;
        match (request, reply) {
            (Request::Updates, Reply::Updates { rows, partial }) => {
                if self.screen == Screen::Updates {
                    let mut ids = std::collections::BTreeSet::new();
                    if rows.iter().all(|row| ids.insert(row.session.target.key())) {
                        self.browser.partial = partial;
                        self.browser.rows = Some(rows);
                        self.problem = None;
                    } else {
                        self.browser.rows = None;
                        self.problem = Some(CHANGED.into());
                    }
                } else {
                    self.checked = None;
                }
            }
            (
                Request::Open { target, at },
                Reply::Located {
                    target: current,
                    terminal,
                    process,
                },
            ) => {
                if matches!(self.screen, Screen::Sessions | Screen::Updates) {
                    if target == current && self.still_listed(&target, at.as_deref()) {
                        self.location = Some(SessionLocation {
                            host: target.host,
                            session: target.session,
                            terminal,
                            process,
                        });
                    } else {
                        self.problem = Some(CHANGED.into());
                    }
                }
            }
            (
                request @ (Request::View
                | Request::Discover
                | Request::Save { .. }
                | Request::Clear { .. }),
                Reply::View { view },
            ) => {
                let saved = matches!(request, Request::Save { .. } | Request::Clear { .. });
                let auto_plan = saved && self.plan_after_save;
                if self
                    .view
                    .as_ref()
                    .is_some_and(|old| !review::same_selection(old, &view))
                {
                    self.retire_plan();
                    if self.screen == Screen::Plan && !saved {
                        self.problem = self.recovered.is_empty().then(|| CHANGED.into());
                    }
                }
                if saved {
                    self.close();
                } else if self.screen == Screen::Edit
                    && let Some(initial) = self.initial.take()
                {
                    self.editor = Some(Editor::new(&view, initial));
                    self.problem = None;
                }
                self.view = Some(view);
                if auto_plan {
                    self.start_plan();
                }
            }
            (Request::Plan { .. }, Reply::Started { ticket }) => {
                self.plan = Some(Plan {
                    ticket,
                    summary: None,
                    suggestions: Vec::new(),
                    sent: Vec::new(),
                });
            }
            (Request::Poll { .. }, Reply::Pending) => (),
            (Request::Poll { ticket, .. }, Reply::Planned { summary, drafts }) => {
                if let Some(plan) = self.plan.as_mut().filter(|plan| plan.ticket == ticket) {
                    plan.summary = Some(summary);
                    plan.suggestions = drafts
                        .into_iter()
                        .map(|draft| Proposal {
                            original: draft.text.clone(),
                            draft,
                        })
                        .collect();
                }
            }
            (Request::Send { ticket, target, .. }, Reply::Sent { target: sent })
                if target == sent =>
            {
                if let Some(plan) = self.plan.as_mut().filter(|plan| plan.ticket == ticket) {
                    plan.suggestions
                        .retain(|proposal| proposal.draft.target != sent);
                    plan.sent.push(sent);
                }
                self.checked = None;
                self.problem = None;
            }
            (request, _) => {
                self.loading = Some(request);
                self.failed(CHANGED.into());
            }
        }
    }

    pub fn failed(&mut self, problem: String) {
        self.checking = None;
        let request = self.loading.take();
        self.plan_after_save = false;
        self.checked = Some(Instant::now());
        if matches!(
            request,
            Some(
                Request::Send { .. }
                    | Request::Poll { .. }
                    | Request::Plan { .. }
                    | Request::View
                    | Request::Discover
            )
        ) {
            self.retire_plan();
        }
        if matches!(request, Some(Request::Updates)) {
            self.browser.rows = None;
        }
        if matches!(request, Some(Request::View | Request::Discover)) {
            self.view = None;
        }
        self.problem = Some(problem);
    }
}
