//! The line that looks for words in a terminal, on a computer and on a phone.
use crate::{theme::Palette, ui::Symbol, view::*};
use egui::Id;

/// The most characters of a search.
const LIMIT: usize = 200;

pub struct FindLine<'a> {
    pub id: Id,
    pub words: &'a mut String,
    pub state: FindState,
    /// A finger needs larger buttons.
    pub touch: bool,
}

/// How far the search is. A place that shows needs no words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FindState {
    #[default]
    Rests,
    /// It goes through the lines that scrolled out.
    Searches,
    Nothing,
}

impl FindState {
    fn words(self) -> Option<&'static str> {
        match self {
            Self::Rests => None,
            Self::Searches => Some("Searching…"),
            Self::Nothing => Some("Nothing found"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindPress {
    /// To the place before this one, further up.
    Earlier,
    Later,
    Close,
}

/// `.findterm`
pub fn find_line<'a>(p: &'static Palette, line: FindLine<'a>) -> El<'a, FindPress> {
    let some = !line.words.trim().is_empty();
    let size = if line.touch { 13.5 } else { 12. };
    let field = Entry {
        id: line.id,
        name: "Find text on screen".to_owned(),
        hint: "Find text on screen".to_owned(),
        text: line.words,
        size,
        ink: p.body,
        lines: false,
        secret: false,
        limit: LIMIT,
    };
    let button = |symbol, label: &str, press| {
        let el = btn_icon(p, Look::Plain, symbol, 14., label).pad(0.);
        let (wide, high) = if line.touch { (38., 34.) } else { (24., 22.) };
        el.w(wide).min_h(high).fixed().on(press)
    };
    let turned = |symbol, label: &str, press| button(symbol, label, press).disabled(!some);
    row()
        .id("find-line")
        .gap(8.)
        .pad(if line.touch {
            (3., 3., 3., 12.)
        } else {
            (7., 9., 7., 15.)
        })
        .fixed()
        .px(size)
        .fill(p.field)
        .border_b(1., p.line)
        .ink(p.muted)
        .kid(icon(Symbol::Search, 14.))
        .kid(row().grow().min_w(0.).pad((2., 6.)).kid(entry(p, field)))
        .maybe(
            line.state
                .words()
                .filter(|_| some)
                .map(|words| text(words).ink(p.muted).no_shrink().nowrap()),
        )
        .kid(
            row()
                .gap(2.)
                .fixed()
                .kid(turned(Symbol::Up, "Previous result", FindPress::Earlier))
                .kid(turned(Symbol::Chevron, "Next result", FindPress::Later))
                .kid(button(
                    Symbol::SmallX,
                    "Close terminal search",
                    FindPress::Close,
                )),
        )
}
