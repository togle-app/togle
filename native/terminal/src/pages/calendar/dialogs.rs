//! Smaller questions of the calendar: whose copy of a meeting to open, and
//! what to keep of one that is over.
use super::Account;
use crate::{pages::route, theme::Palette, ui::Symbol, view::*};
use egui::Id;
use taffy::prelude::AlignItems;

/// What someone did with the copies of a meeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnersAction {
    Open(usize),
    Close,
}

/// The same meeting in the calendars of several computers.
pub struct Owners {
    pub title: String,
    pub calendars: Vec<Account>,
}

pub fn owners<'a>(p: &'static Palette, page: &'a Owners) -> Dialog<'a, OwnersAction> {
    let calendars = page.calendars.iter().enumerate().map(|(at, one)| {
        press(p)
            .css(|css| css.justify_self = None)
            .justify(taffy::prelude::JustifyContent::FLEX_START)
            .gap(11.)
            .pad(11.)
            .radius(9.)
            .border(1., p.line)
            .fill(p.paper)
            .kids([dot(one.color), strong(p, &one.name), space()])
            .kid(icon(Symbol::Right, 15.).ink(p.muted))
            .label(&one.name)
            .on(OwnersAction::Open(at))
    });
    Dialog {
        title: "Choose a calendar".to_owned(),
        width: 420.,
        body: col()
            .align(AlignItems::STRETCH)
            .gap(9.)
            .kid(strong(p, &page.title).mb(4.))
            .kids(calendars),
        footer: vec![btn(p, Look::Plain, "Cancel").on(OwnersAction::Close)],
        close: OwnersAction::Close,
    }
}

/// What someone did with the recap that they write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecapAction {
    Save,
    Close,
}

/// What stays of a meeting, before it is saved.
pub struct RecapEdit {
    pub title: String,
    /// Why it can't be saved now.
    pub problem: Option<String>,
    pub ready: bool,
    /// It is on its way.
    pub saves: bool,
}

/// The texts of [`RecapEdit`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecapText {
    pub recap: String,
    /// One follow-up in each line.
    pub tasks: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecapField {
    Recap,
    Tasks,
}

impl RecapField {
    pub fn id(self) -> Id {
        Id::new(("meeting recap", self as u8))
    }
}

/// `app` is the width of the whole window.
pub fn recap_edit<'a>(
    p: &'static Palette,
    page: &'a RecapEdit,
    typed: &'a mut RecapText,
    focused: Option<RecapField>,
    app: f32,
) -> Dialog<'a, RecapAction> {
    let RecapText { recap, tasks } = typed;
    let area = |one: RecapField, value: &'a mut String, hint: &str, high: f32| {
        field(p, focused == Some(one))
            .align(AlignItems::START)
            .h(high)
            .kid(textarea_in(p, p.body, one.id(), value, hint, 14.).h(high - 22.))
    };
    Dialog {
        title: "Review meeting recap".to_owned(),
        width: 478.,
        body: route::rows(app)
            .kid(h3(p, &page.title))
            .kid(titled(
                p,
                "Recap",
                area(RecapField::Recap, recap, "What did you agree on?", 150.),
                None,
            ))
            .kid(titled(
                p,
                "Suggested tasks",
                area(RecapField::Tasks, tasks, "One task in each line", 110.),
                Some("Up to 20 tasks. You choose later which ones go to Tasks."),
            ))
            .maybe(page.problem.as_ref().map(|why| route::warning(p, why))),
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(RecapAction::Close),
            btn(
                p,
                Look::Primary,
                if page.saves {
                    "Saving…"
                } else {
                    "Save recap"
                },
            )
            .disabled(!page.ready)
            .on(RecapAction::Save),
        ],
        close: RecapAction::Close,
    }
}
