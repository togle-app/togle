//! The pages of a goal: its editor, its sessions and the plan for the next
//! steps.
use super::{Goals, Request, Screen, editor::Edit, sessions};
use crate::{
    pages::settings::{Button, Line, Part, show_parts},
    ui::{Density, page::Page},
    view::{self, Look, h2},
};
use egui::{Context, Ui};
use std::hash::Hash;
use togle_session::{AttentionId, goals::GoalTarget};

/// What a press on these pages asks for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Press {
    Refresh,
    /// Saves or clears the goal, or asks about a session. Planning can follow
    /// a save.
    Send(Request, bool),
    Decide(AttentionId),
    Edit(Edit),
    /// Sends the message for this session as it stands on the screen.
    Message(GoalTarget),
    /// Goes back to the message that Geni suggested.
    Reset(GoalTarget),
    Copy(String),
    /// Asks whether the edits should go, or stops asking.
    Ask(bool),
    Discard,
}

/// Shows some parts of a page and returns the first press.
pub(super) fn put(ui: &mut Ui, key: impl Hash, parts: Vec<Part<'_, Press>>) -> Option<Press> {
    if parts.is_empty() {
        return None;
    }
    show_parts(ui, key, parts).into_iter().next()
}

pub(super) fn small<'a>(words: impl Into<String>) -> Part<'a, Press> {
    Part::Line(Line::Small(words.into()))
}

pub(super) fn warning<'a>(words: impl Into<String>) -> Part<'a, Press> {
    Part::Line(Line::Warning(words.into()))
}

/// Asks again before something goes for good.
pub(super) fn question<'a>(
    (title, text): (&str, &str),
    (no, keep): (&str, Press),
    (yes, go): (&str, Press),
    enabled: bool,
) -> Part<'a, Press> {
    let buttons = [
        Button::new(Look::Plain, no, keep),
        Button::new(Look::Danger, yes, go),
    ];
    let buttons = buttons.map(|button| button.when(enabled));
    Part::Line(Line::Review(vec![
        Line::Strong(title.into()),
        Line::Text(text.into()),
        Line::Buttons(buttons.into()),
    ]))
}

impl Goals {
    pub(super) fn writing(&self) -> bool {
        self.queued.as_ref().is_some_and(Request::writes)
            || self.loading.as_ref().is_some_and(Request::writes)
    }

    pub(super) fn list_sessions(&mut self) {
        self.search.clear();
        self.screen = Screen::Sessions;
    }

    /// `name` is the assistant and `host` the computer that runs it. Returns
    /// the question that someone wants to answer.
    pub fn show(&mut self, ui: &mut Ui, (name, host): (&str, &str)) -> Option<AttentionId> {
        let heading = match self.screen {
            Screen::Home => return None,
            Screen::Edit if self.view.as_ref().is_some_and(|view| view.title.is_some()) => {
                "Edit goal"
            }
            Screen::Edit => "Set goal",
            Screen::Sessions => "Linked sessions",
            Screen::Plan if !self.recovered.is_empty() => "Review edits",
            Screen::Plan => "Next steps",
        };
        let writing = self.writing();
        let opening = matches!(self.queued, Some(Request::Open { .. }))
            || matches!(self.loading, Some(Request::Open { .. }));
        let page = Page {
            density: Density::Desktop,
            id: ui.id().with(("geni-goal", host, heading)),
            back: "Back to Ask Geni",
            locked: writing,
            busy: writing || opening || self.checking.is_some() || self.reading(),
        };
        let enabled = !writing && !opening;
        let (back, pressed) = page.show(ui, |ui| self.contents(ui, heading, (name, host), enabled));
        if back {
            self.close();
            return None;
        }
        self.press(ui.ctx(), pressed?)
    }

    pub(super) fn press(&mut self, ctx: &Context, press: Press) -> Option<AttentionId> {
        match press {
            Press::Refresh => {
                self.problem = None;
                self.checked = None;
            }
            Press::Send(request, plan) => {
                self.discover |= request == Request::Discover;
                self.queued = Some(request);
                self.plan_after_save = plan;
                self.problem = None;
            }
            Press::Decide(id) => return Some(id),
            Press::Edit(edit) => {
                if let (Some(editor), Some(view)) = (&mut self.editor, &self.view) {
                    editor.change(view, edit);
                }
            }
            Press::Message(target) => {
                let plan = self.plan.as_ref().zip(self.view.as_ref());
                let message = plan.and_then(|(plan, view)| plan.message(view, &target));
                if let Some(message) = message {
                    return self.press(ctx, Press::Send(message, false));
                }
            }
            Press::Reset(target) => {
                if let Some(plan) = &mut self.plan {
                    plan.reset(&target);
                }
            }
            Press::Copy(text) => ctx.copy_text(text),
            Press::Ask(ask) => self.confirm_discard = ask,
            Press::Discard => {
                self.recovered.clear();
                self.close();
            }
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
                Screen::Plan => self.recovered.is_empty() && self.waiting_for_plan(),
            }
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        heading: &str,
        (name, host): (&str, &str),
        enabled: bool,
    ) -> Option<Press> {
        ui.spacing_mut().item_spacing.y = 17.;
        let mut head = vec![Part::Own(h2(view::colors(ui), heading))];
        if let Some(problem) = &self.problem {
            head.push(warning(problem));
            let again = Button::new(Look::Outline, "Refresh goal", Press::Refresh);
            head.push(again.when(enabled).into());
        }
        let again = put(ui, "head", head);
        if again.is_some() {
            return again;
        }
        match self.screen {
            Screen::Home => None,
            Screen::Sessions => {
                let view = self.view.as_ref()?;
                sessions::linked(ui, view, host, &mut self.search, enabled)
            }
            Screen::Plan if !self.recovered.is_empty() => self.show_recovered(ui),
            Screen::Plan => {
                let (view, plan) = (self.view.as_ref()?, self.plan.as_mut()?);
                let title = view
                    .title
                    .clone()
                    .map(|title| Part::Line(Line::Strong(title)));
                put(ui, "title", title.into_iter().collect());
                ui.add_enabled_ui(enabled, |ui| plan.show(ui, view, host))
                    .inner
            }
            Screen::Edit => {
                let (view, editor) = (self.view.as_ref()?, self.editor.as_mut()?);
                ui.push_id(("edit", host, &view.at), |ui| {
                    editor.show(ui, view, (name, host), enabled)
                })
                .inner
            }
        }
    }
}
