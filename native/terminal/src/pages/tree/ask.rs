//! A small dialog: one name to write, or a question to answer.
use super::form::*;
use crate::{
    pages::route::warning,
    view::{Look, *},
};
use egui::{Context, Id};

pub struct Ask {
    pub title: String,
    /// What it asks about.
    pub words: String,
    /// The field and what is written in it.
    pub field: Option<(String, String)>,
    /// What the button says.
    pub yes: String,
    /// The answer takes something away.
    pub danger: bool,
    pub ready: bool,
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    Close,
}

pub fn id() -> Id {
    Id::new("ask")
}

/// Says why a dialog can't open now, with a button when there is something to
/// do about it.
pub fn notice<'a, A: Clone>(
    form: Fields,
    title: &str,
    words: &str,
    offer: Option<(&str, A)>,
    close: A,
) -> Dialog<'a, A> {
    let press = |(words, action)| btn(form.p, Look::Soft, words).on(action);
    Dialog {
        title: title.to_owned(),
        width: 478.,
        body: block().kid(para(words)),
        footer: offer.map(press).into_iter().collect(),
        close,
    }
}

/// Where the name is written.
pub fn field() -> Id {
    id().with("field")
}

pub fn dialog(form: Fields, page: &mut Ask) -> Dialog<'_, Answer> {
    let p = form.p;
    let look = if page.danger {
        Look::Danger
    } else {
        Look::Primary
    };
    let footer = vec![
        btn(p, Look::Plain, "Cancel").on(Answer::Close),
        btn(p, look, &page.yes)
            .disabled(!page.ready)
            .on(Answer::Yes),
    ];
    let mut rows = form
        .rows()
        .maybe((!page.words.is_empty()).then(|| para(&page.words)));
    if let Some((name, value)) = &mut page.field {
        rows = rows.kid(form.line(field(), name, value, ""));
    }
    Dialog {
        title: page.title.clone(),
        width: 412.,
        body: rows.maybe(page.problem.as_ref().map(|words| warning(p, words).m(0.))),
        footer,
        close: Answer::Close,
    }
}

/// Shows the dialog and returns the answer.
pub fn show(ctx: &Context, page: &mut Ask) -> Option<Answer> {
    let form = Fields::new(ctx);
    let entered = form.entered(ctx, field());
    let mut seen = crate::view::dialog(ctx, id(), form.narrow, dialog(form, page));
    if page.field.is_some() {
        starts_in(ctx, id(), field());
    }
    if entered && page.ready {
        seen.actions.push(Answer::Yes);
    }
    seen.actions.pop()
}
