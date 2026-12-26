//! What waits for someone, and what runs or happened lately, in one dialog.
use crate::{
    theme::{Palette, palette},
    ui::Symbol,
    view::*,
};
use egui::{Align, Context, Id};
use taffy::prelude::{AlignItems, JustifyContent};

pub struct Overview<'a> {
    /// The computer that knows it.
    pub host: &'a str,
    /// Why it can't tell anything now.
    pub away: Option<&'a str>,
    /// Shows what runs and happened instead of what waits.
    pub activity: bool,
    /// How many of those that wait were not on the screen yet.
    pub unseen: usize,
    pub rows: &'a [NoticeRow],
    /// The computers that gave no answer.
    pub missing: &'a [String],
    pub earlier: Option<Earlier>,
}

/// The computer knows more of what happened than the rows say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Earlier {
    /// The row that it follows.
    pub after: usize,
    /// It is on its way.
    pub reading: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeRow {
    pub symbol: Symbol,
    pub title: String,
    pub detail: String,
    /// The word at its end, which says what a press does. Without one there is
    /// nothing to open.
    pub action: String,
    /// It was not on the screen yet.
    pub new: bool,
    /// Someone can take it off the list for good.
    pub dismiss: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverviewAction {
    /// Shows what waits, or what runs and happened.
    Show {
        activity: bool,
    },
    Open(usize),
    Dismiss(usize),
    /// Reads what happened before.
    Earlier,
    Close,
}

/// Shows the dialog. The second value names the new rows that someone sees
/// now, at least half of each.
pub fn overview(
    ctx: &Context,
    narrow: bool,
    page: Overview<'_>,
) -> (Seen<OverviewAction>, Vec<usize>) {
    let p = palette(&ctx.style().visuals);
    let title = "Geni overview".to_owned();
    let close = OverviewAction::Close;
    let id = Id::new("geni-overview");
    if let Some(words) = page.away {
        let shown = Dialog {
            title,
            width: 478.,
            body: block().kid(para(words)),
            footer: Vec::new(),
            close,
        };
        return (dialog(ctx, id, narrow, shown), Vec::new());
    }
    let tabs = [(false, "Decisions", None), (true, "Activity", None)];
    let tabs = seg(p, &page.activity, tabs, |activity| OverviewAction::Show {
        activity,
    });
    let mut above = match page.activity {
        true => format!("{} · Running work, schedules and recent results", page.host),
        false => format!("{} · {} open", page.host, page.rows.len()),
    };
    if !page.activity && page.unseen > 0 {
        above.push_str(&format!(" · {} unseen", page.unseen));
    }
    let mut rows: Vec<_> = page
        .rows
        .iter()
        .enumerate()
        .map(|(at, row)| notice(p, at, row))
        .collect();
    if let Some(earlier) = page.earlier {
        let step = crate::view::earlier(
            p,
            "activity",
            earlier.reading,
            narrow,
            OverviewAction::Earlier,
        );
        rows.insert(rows.len().min(earlier.after + 1), step);
    }
    let nothing = match page.activity {
        true => "No shared activity yet.",
        false => "You’re caught up.",
    };
    let below = match page.activity {
        true => "Based on current access. Open the original item for its full history.",
        false => "Opening an item leaves it here until you resolve it.",
    };
    let list = block()
        .mb(12.)
        .kids(rows)
        .kid_if(page.rows.is_empty(), || para(nothing));
    let shown = Dialog {
        title,
        width: 478.,
        body: block().kids([
            // A phone sets these labels a little smaller.
            tabs.each(|tab| tab.flexes(1., 1., 0.).when(narrow, |tab| tab.px(12.))),
            para(above).px(13.).ink(p.muted).m((22., 0., 6.)),
            block().kid_if(!page.missing.is_empty(), || {
                let names = page.missing.join(", ");
                small(p, format!("No reply from {names}")).mb(6.)
            }),
            list,
            small(p, below),
        ]),
        footer: Vec::new(),
        close,
    };
    let seen = dialog(ctx, id, narrow, shown);
    let room = seen.place("dialog-body");
    let new = page.rows.iter().enumerate().filter(|(_, row)| row.new);
    let shows = |at: usize| {
        let (room, row) = (room?, seen.place(("notice", at))?);
        Some(row.intersect(room).height() >= row.height() / 2.)
    };
    let shown = new.filter_map(|(at, _)| (shows(at)?).then_some(at));
    let shown = shown.collect();
    (seen, shown)
}

/// One row. A press on it leads somewhere, unless it only tells something.
fn notice(p: &'static Palette, at: usize, row: &NoticeRow) -> El<'static, OverviewAction> {
    let mark = if row.new { p.accent } else { p.muted };
    let leads = !row.action.is_empty();
    let line = if leads { press(p).wide() } else { flex() };
    let line = line
        .align(AlignItems::CENTER)
        .justify(JustifyContent::FLEX_START)
        .text_align(Align::Min)
        .gap(10.)
        .pad((13., 4.))
        .radius(7.)
        .kids([
            icon(row.symbol, 16.).ink(mark),
            block().min_w(0.).grow().kids([
                text(&row.title).font(14., 610).line(1.4).ink(p.ink),
                small(p, &row.detail).mt(3.),
            ]),
        ]);
    let line = if leads {
        line.hover(move |skin| {
            skin.fill(p.hair);
        })
        .kids([
            text(&row.action)
                .font(12., 530)
                .ink(p.accent)
                .max_w_part(0.26),
            icon(Symbol::Right, 14.).ink(p.muted),
        ])
        // The detail says why the row waits, so it is read out too.
        .label(format!("{} · {} · {}", row.action, row.title, row.detail))
        .on(OverviewAction::Open(at))
    } else {
        line
    };
    let line = line.id(("notice", at));
    if !row.dismiss {
        return line.border_b(1., p.hair);
    }
    let gone = btn_icon(p, Look::Text, Symbol::SmallX, 14., "Dismiss")
        .label(format!("Dismiss {}", row.title))
        .on(OverviewAction::Dismiss(at));
    flex()
        .align(AlignItems::CENTER)
        .border_b(1., p.hair)
        .kids([line.grow().min_w(0.), gone.no_shrink()])
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{RawInput, Rect, pos2, vec2};

    fn rows(count: usize) -> Vec<NoticeRow> {
        let row = |at: usize| NoticeRow {
            symbol: Symbol::Tasks,
            title: format!("Task {at}"),
            detail: "Studio PC · Needs input".into(),
            action: "Answer".into(),
            new: at != 1,
            dismiss: false,
        };
        (0..count).map(row).collect()
    }

    #[test]
    fn only_rows_on_the_screen_count_as_seen() {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        let rows = rows(20);
        let mut shown = Vec::new();
        for _ in 0..4 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 500.))),
                ..RawInput::default()
            };
            let _ = ctx.run(input, |ctx| {
                let page = Overview {
                    host: "Studio PC",
                    away: None,
                    activity: false,
                    unseen: 19,
                    rows: &rows,
                    missing: &[],
                    earlier: None,
                };
                shown = overview(ctx, false, page).1;
            });
        }
        assert!(shown.contains(&0) && shown.contains(&2), "{shown:?}");
        assert!(!shown.contains(&1), "it is not new");
        assert!(!shown.contains(&19), "it is below the edge");
    }
}
