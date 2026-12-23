//! The pages of a goal: its editor, its sessions, their updates and the
//! plan for the next steps.
use super::{Density, Goals, Request, Screen, sessions::Selection};
use crate::ui::page::{self, ButtonStyle, Page, Words, button};
use egui::Ui;
use togle_session::AttentionId;

/// What a press on these pages asks for.
pub(super) enum Step {
    Refresh,
    /// Saves, clears or sends. Planning can follow a save.
    Send(Request, bool),
    Decide(AttentionId),
}

impl Goals {
    pub(super) fn writing(&self) -> bool {
        self.queued.as_ref().is_some_and(Request::writes)
            || self.loading.as_ref().is_some_and(Request::writes)
    }

    pub(super) fn list_sessions(&mut self) {
        self.browser = Default::default();
        self.screen = Screen::Sessions;
    }

    /// `name` is the assistant and `host` the computer that runs it. Returns
    /// the question that someone wants to answer.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        (name, host): (&str, &str),
    ) -> Option<AttentionId> {
        let heading = match self.screen {
            Screen::Home => return None,
            Screen::Edit if self.view.as_ref().is_some_and(|view| view.title.is_some()) => {
                "Edit goal"
            }
            Screen::Edit => "Set goal",
            Screen::Sessions => "Linked sessions",
            Screen::Updates => "Latest updates",
            Screen::Plan if !self.recovered.is_empty() => "Review edits",
            Screen::Plan => "Next steps",
        };
        let writing = self.writing();
        let opening = matches!(self.queued, Some(Request::Open { .. }))
            || matches!(self.loading, Some(Request::Open { .. }));
        let page = Page {
            density,
            id: ui.id().with(("geni-goal", host, heading)),
            back: "Back to Ask Geni",
            locked: writing,
            busy: writing || opening || self.checking.is_some() || self.reading(),
        };
        let mut step = None;
        if density == Density::Desktop
            && self.screen == Screen::Edit
            && let (Some(editor), Some(view)) = (&self.editor, &self.view)
        {
            let bar = page.id.with("bar");
            step = page::sticky(ui, density, bar, |ui| {
                editor.save(ui, density, view, !writing)
            });
        }
        let (back, pressed) = page.show(ui, |ui| {
            page::heading(ui, density, heading, None);
            self.contents(ui, density, (name, host), !writing && !opening)
        });
        if back {
            self.close();
            return None;
        }
        match pressed.or(step)? {
            Step::Refresh => {
                self.problem = None;
                self.checked = None;
            }
            Step::Send(request, plan) => {
                self.discover |= request == Request::Discover;
                self.queued = Some(request);
                self.plan_after_save = plan;
                self.problem = None;
            }
            Step::Decide(id) => return Some(id),
        }
        None
    }

    /// The first answer for this page is still on its way.
    fn reading(&self) -> bool {
        self.problem.is_none()
            && match self.screen {
                Screen::Home => false,
                Screen::Edit => self.editor.is_none(),
                Screen::Sessions => self.view.is_none(),
                Screen::Updates => self.browser.rows.is_none(),
                Screen::Plan => self.recovered.is_empty() && self.waiting_for_plan(),
            }
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        density: Density,
        (name, host): (&str, &str),
        enabled: bool,
    ) -> Option<Step> {
        if let Some(problem) = &self.problem {
            Words::Problem.show(ui, density, problem);
            let again = if self.screen == Screen::Updates {
                "Refresh updates"
            } else {
                "Refresh goal"
            };
            if button(ui, density, again, ButtonStyle::Secondary, enabled).clicked() {
                return Some(Step::Refresh);
            }
        }
        match self.screen {
            Screen::Home => None,
            Screen::Updates => {
                let selection = self.browser.updates(ui, density, host, enabled)?;
                Some(Step::from(selection))
            }
            Screen::Sessions => {
                let view = self.view.as_ref()?;
                let selection = self.browser.linked(ui, density, host, view, enabled)?;
                Some(Step::from(selection))
            }
            Screen::Plan if !self.recovered.is_empty() => {
                self.show_recovered(ui, density);
                None
            }
            Screen::Plan => {
                let (view, plan) = (self.view.as_ref()?, self.plan.as_mut()?);
                if let Some(title) = &view.title {
                    Words::Title.show(ui, density, title);
                }
                let form = ui.add_enabled_ui(enabled, |ui| plan.show(ui, density, view, host));
                form.inner.map(|request| Step::Send(request, false))
            }
            Screen::Edit => {
                let (view, editor) = (self.view.as_ref()?, self.editor.as_mut()?);
                let id = ("edit", host, &view.at);
                let form = ui.push_id(id, |ui| {
                    editor.show(ui, density, view, (name, host), enabled)
                });
                form.inner
            }
        }
    }
}

impl From<Selection> for Step {
    fn from(selection: Selection) -> Self {
        match selection {
            Selection::Review(id) => Self::Decide(id),
            Selection::Open(request) => Self::Send(request, false),
        }
    }
}
