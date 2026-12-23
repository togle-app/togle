//! The current goal. It keeps its own place above the conversation, which
//! follows the newest message and would carry the goal's actions away.
use super::{Density, Goals, Request, Screen};
use crate::ui::page::{Card, SmallStyle, Words, actions, small_button};
use egui::{ScrollArea, Ui};
use togle_session::{AttentionId, goals::GoalView};

/// What a press on the card asks for.
enum Step {
    Refresh,
    Edit,
    Sessions,
    /// Asks about the session that waits for a decision.
    Decide(AttentionId),
    /// Finds the session that waits on its own computer first.
    Locate(Request),
    Plan,
    /// Shows the plan, or the edits that outlived it.
    Review,
}

impl Goals {
    pub fn home(&mut self, ui: &mut Ui, density: Density, enabled: bool) -> Option<AttentionId> {
        let named = self.view.as_ref().is_some_and(|view| view.title.is_some());
        let quiet = self.problem.is_none() && self.recovered.is_empty() && !named;
        if !self.available || self.shown() || quiet {
            return None;
        }
        let enabled = enabled && !self.writing();
        let most = match density {
            Density::Desktop => 198.,
            Density::Touch => 246.,
        };
        let output = ScrollArea::vertical()
            .id_salt("current-goal")
            .max_height((ui.available_height() * 0.58).clamp(36., most))
            .min_scrolled_height(24.)
            .auto_shrink([false, true])
            .show(ui, |ui| self.card(ui, density, enabled));
        match output.inner? {
            Step::Refresh => {
                self.problem = None;
                self.checked = None;
            }
            Step::Edit => self.open(""),
            Step::Sessions => self.list_sessions(),
            Step::Decide(id) => return Some(id),
            Step::Locate(request) => {
                self.list_sessions();
                self.queued = Some(request);
                self.problem = None;
            }
            Step::Plan => self.start_plan(),
            Step::Review => self.screen = Screen::Plan,
        }
        None
    }

    fn card(&self, ui: &mut Ui, density: Density, enabled: bool) -> Option<Step> {
        ui.spacing_mut().item_spacing.y = 8.;
        let mut step = None;
        if let Some(problem) = &self.problem {
            Words::Problem.show(ui, density, problem);
            if chip(ui, density, "Refresh goal", enabled) {
                step = Some(Step::Refresh);
            }
        }
        if !self.recovered.is_empty() && chip(ui, density, "Review edits", enabled) {
            step = Some(Step::Review);
        }
        if let Some(view) = &self.view
            && let Some(title) = &view.title
        {
            let pressed = Card::Marked.show(ui, density, |ui| {
                self.goal(ui, density, view, title, enabled)
            });
            step = pressed.or(step);
        }
        step
    }

    fn goal(
        &self,
        ui: &mut Ui,
        density: Density,
        view: &GoalView,
        title: &str,
        enabled: bool,
    ) -> Option<Step> {
        let planning = self
            .plan
            .as_ref()
            .is_some_and(|plan| plan.summary.is_none());
        let count = view.linked.len();
        let mut step = None;
        actions(ui, density, |ui| {
            Words::Small.show(ui, density, "Current goal");
            let sessions = match count {
                0 => String::new(),
                1 => "1 session".into(),
                _ => format!("{count} sessions"),
            };
            if count > 0 && chip(ui, density, &sessions, enabled) {
                step = Some(Step::Sessions);
            }
            if chip(ui, density, "Edit goal", enabled && !planning) {
                step = Some(Step::Edit);
            }
        });
        Words::Title.show(ui, density, title);
        match density {
            Density::Desktop => Words::Note.show(ui, density, view.progress()),
            Density::Touch => Words::Body.show(ui, density, view.progress()),
        };
        if view.missing > 0 {
            let missing = format!("{} unavailable · Check the device or sign-in", view.missing);
            Words::Small.show(ui, density, missing);
        }
        actions(ui, density, |ui| {
            if let Some(row) = view.blocker()
                && chip(ui, density, "Review blocker", enabled)
            {
                // The number of a question means nothing on another
                // computer. The exact session has to be found there first.
                step = Some(row.review.map_or_else(
                    || {
                        Step::Locate(Request::Open {
                            at: Some(view.at.clone()),
                            target: row.target.clone(),
                        })
                    },
                    Step::Decide,
                ));
            }
            let plan = if planning {
                "Planning…"
            } else {
                "Review plan"
            };
            if self.plan.is_some() && chip(ui, density, plan, enabled) {
                step = Some(Step::Review);
            }
            let ready = enabled && !self.review_blocked();
            if count > 0
                && view.can_plan
                && !planning
                && chip(ui, density, "Plan next steps", ready)
            {
                step = Some(Step::Plan);
            }
        });
        step
    }
}

/// The desktop shows these as links.
fn chip(ui: &mut Ui, density: Density, label: &str, enabled: bool) -> bool {
    let style = match density {
        Density::Desktop => SmallStyle::Quiet,
        Density::Touch => SmallStyle::Plain,
    };
    small_button(ui, density, label, style, enabled).clicked()
}
