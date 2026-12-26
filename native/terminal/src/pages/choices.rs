//! A dialog with a few things to choose from, each one a row of its own. The
//! phone shows with it what stands behind three dots.
use super::{route::warning, tree::form::Fields};
use crate::{
    theme::Palette,
    ui::Symbol,
    view::{self, Dialog, *},
};
use egui::{Context, Id};
use taffy::prelude::JustifyContent;

/// One row.
pub struct Choice<A> {
    pub symbol: Symbol,
    pub words: String,
    /// Follows the words in quiet letters, such as the name of an agent.
    pub note: String,
    /// It takes something away.
    pub danger: bool,
    pub enabled: bool,
    pub press: A,
}

impl<A> Choice<A> {
    pub fn new(symbol: Symbol, words: impl Into<String>, press: A) -> Self {
        Self {
            symbol,
            words: words.into(),
            note: String::new(),
            danger: false,
            enabled: true,
            press,
        }
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    pub const fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// `.snooze-option`: the box of a row, with its icon and an arrow around
/// `words`.
pub fn option<'a, A>(p: &'static Palette, symbol: Symbol, words: El<'a, A>) -> El<'a, A> {
    press(p)
        .wide()
        .justify(JustifyContent::FLEX_START)
        .gap(10.)
        .pad((11., 12.))
        .radius(10.)
        .border(1., p.line)
        .fill(p.paper)
        .px(13.)
        .hover(|skin| {
            skin.fill(p.raised).edge(p.border);
        })
        .kids([
            icon(symbol, 17.).ink(p.muted),
            words.grow(),
            icon(Symbol::Right, 17.).ink(p.muted),
        ])
}

/// What the dialog says above its rows.
#[derive(Clone, Copy, Default)]
pub struct About<'w> {
    pub title: &'w str,
    /// Nothing when the title is enough.
    pub words: &'w str,
    pub problem: Option<&'w str>,
}

/// Shows the dialog. Returns what someone chose, or `close`.
pub fn choose<A>(
    ctx: &Context,
    id: Id,
    about: About<'_>,
    choices: Vec<Choice<A>>,
    close: A,
) -> Option<A> {
    let form = Fields::new(ctx);
    let p = form.p;
    let last = choices.len().saturating_sub(1);
    let rows = choices.into_iter().enumerate().map(|(at, one)| {
        let label = match one.note.as_str() {
            "" => one.words.clone(),
            note => format!("{} · {note}", one.words),
        };
        let noted = !one.note.is_empty();
        let words = row()
            .gap(8.)
            .min_w(0.)
            .kid(text(&one.words).when(one.danger, |el| el.ink(p.bad)))
            .when(noted, |el| {
                el.kid(text(&one.note).ink(p.muted).weight(450).ellipsis().grow())
            });
        option(p, one.symbol, words)
            .mb(if at == last { 13. } else { 8. })
            .label(label)
            .disabled(!one.enabled)
            .on(one.press)
    });
    let says = |words: &str| (!words.is_empty()).then(|| para(words).mb(12.));
    let shown = Dialog {
        title: about.title.to_owned(),
        width: 478.,
        body: block()
            .maybe(says(about.words))
            .maybe(about.problem.map(|words| warning(p, words)))
            .kids(rows),
        footer: Vec::new(),
        close,
    };
    view::dialog(ctx, id, form.narrow, shown).actions.pop()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Density, probe::Probe};

    #[test]
    fn a_row_says_what_it_does_and_a_closed_one_does_nothing() {
        let draw = |ctx: &Context| {
            let rows = vec![
                Choice::new(Symbol::ArrowNe, "Open agent", 1).note("Storefront"),
                Choice::new(Symbol::Pencil, "Rename task", 2).enabled(false),
            ];
            let about = About {
                title: "Task options",
                ..About::default()
            };
            choose(ctx, Id::new("menu"), about, rows, 0)
        };
        for (name, expected) in [
            ("Open agent · Storefront", vec![1]),
            ("Close dialog", vec![0]),
        ] {
            let mut probe = Probe::new(Density::Touch);
            let mut done = Vec::new();
            probe.show(|ui| done.extend(draw(ui.ctx())));
            probe.press(name, |ui| done.extend(draw(ui.ctx())));
            assert_eq!(done, expected, "{name}");
            assert!(probe.says("Rename task") && !probe.offers("Rename task"));
        }
    }
}
