//! The folders of a computer that new work starts in with one press.
use super::{Starters, form::*, starters};
use crate::{
    pages::route::warning,
    ui::Symbol,
    view::{Look, *},
};
use egui::{Context, Id};
use taffy::prelude::{AlignItems, JustifyContent};

pub struct Pinned {
    pub name: String,
    pub path: String,
    /// The account that its agents use. No options, no list.
    pub accounts: Choices,
    pub chosen: bool,
    pub starters: Starters,
}

pub struct Folders {
    pub computer: String,
    pub pinned: Vec<Pinned>,
    /// The paths of the folders that its sessions use.
    pub recent: Vec<String>,
    /// The path that someone writes.
    pub path: String,
    pub hint: String,
    pub accounts: Choices,
    /// Below the path.
    pub help: String,
    /// Why nothing can start there now.
    pub warning: Option<String>,
    /// Someone can look for a folder without writing its path.
    pub browse: bool,
    pub open: bool,
    /// The path is a new one.
    pub ready: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FoldersAction {
    Unpin(usize),
    Account(usize, usize),
    Terminal(usize),
    Agent(usize),
    /// Pins one of the recent folders.
    Recent(usize),
    /// The account for the path.
    With(usize),
    Pin,
    Browse,
    Close,
}

pub fn id() -> Id {
    Id::new("folders")
}

/// Where a path is written.
pub fn path() -> Id {
    id().with("path")
}

/// A `select` that is as wide as its options.
fn account<'a>(
    form: Fields,
    key: String,
    name: &str,
    of: &Choices,
    open: bool,
) -> El<'a, FoldersAction> {
    let list = select(form.p, name, of.value(), 14.);
    list.fits(of.options.clone()).id(key).disabled(!open)
}

fn entry<'a>(form: Fields, index: usize, one: &Pinned, open: bool) -> El<'a, FoldersAction> {
    let p = form.p;
    let unpin = format!("Unpin {}", one.name);
    let hit = if form.narrow { (37., 38.) } else { (31., 31.) };
    let size = if form.narrow { 18. } else { 16. };
    let name = strong(p, &one.path).px(13.).ellipsis().tip(&one.path);
    let title = row().kids([
        icon(Symbol::Folder, 17.),
        name.grow(),
        btn_icon(p, Look::Plain, Symbol::SmallX, 16., &unpin)
            .disabled(!open)
            .on(FoldersAction::Unpin(index)),
    ]);
    let label = format!("Account for {}", one.name);
    let controls = row()
        .wrap()
        .mt(5.)
        .kid_if(!one.accounts.options.is_empty(), || {
            account(
                form,
                format!("account-{index}"),
                &label,
                &one.accounts,
                open,
            )
        })
        .kids([
            space(),
            starters(
                p,
                &one.starters,
                hit,
                size,
                FoldersAction::Terminal(index),
                FoldersAction::Agent(index),
            ),
        ]);
    col()
        .align(AlignItems::STRETCH)
        .pad((10., 12.))
        .radius(10.)
        .fill(p.field)
        .border(1., if one.chosen { p.accent } else { p.line })
        .kids([title, controls])
}

/// `.g-result`: one of several things to take.
pub(super) fn result<'a, A>(form: Fields, symbol: Symbol, words: &str) -> El<'a, A> {
    let p = form.p;
    press(p)
        .wide()
        .justify(JustifyContent::FLEX_START)
        .gap(10.)
        .pad((11., 12.))
        .radius(10.)
        .fill(p.paper)
        .border(1., p.line)
        .px(13.)
        .hover(|skin| {
            skin.fill(p.raised).edge(p.border);
        })
        .kids([
            icon(symbol, 17.).ink(p.muted),
            text(words).ellipsis().grow(),
        ])
}

/// `<ProjectPicker>`
pub fn dialog(form: Fields, page: &mut Folders) -> Dialog<'_, FoldersAction> {
    let p = form.p;
    let open = page.open;
    let pinned = page.pinned.iter().enumerate();
    let pinned = pinned.map(|(index, one)| entry(form, index, one, open));
    let last = page.recent.len().saturating_sub(1);
    let recent = page.recent.iter().enumerate().map(|(index, path)| {
        result(form, Symbol::Pin, path)
            .mb(if index == last { 13. } else { 8. })
            .kid(small(p, "Pin").mt(3.))
            .label(format!("Pin {path}"))
            .tip(path)
            .disabled(!open)
            .on(FoldersAction::Recent(index))
    });
    let written = form
        .loose(path(), "Folder path", &mut page.path, &page.hint)
        .when(form.narrow, |el| el.wide())
        .when(!form.narrow, |el| el.grow().min_w(110.));
    let listed = !page.accounts.options.is_empty();
    let new = block()
        .kid(h3(p, "Pin another folder"))
        .kid(
            row()
                .wrap()
                .m((7., 0.))
                .kid(written)
                .kid_if(listed, || {
                    account(
                        form,
                        "account".into(),
                        "Folder account",
                        &page.accounts,
                        true,
                    )
                })
                .kid(
                    btn(p, Look::Soft, "Pin")
                        .disabled(!page.ready)
                        .on(FoldersAction::Pin),
                ),
        )
        .kid(small(p, &page.help))
        .kid_if(page.browse, || {
            row().mt(9.).kid(
                btn_with(p, Look::Plain, Symbol::Folder, "Choose a folder…")
                    .disabled(!open)
                    .on(FoldersAction::Browse),
            )
        });
    let rows = form
        .rows()
        .kid(para(
            "Pin a folder for quick access to a new terminal or agent.",
        ))
        .maybe(page.warning.as_ref().map(|words| warning(p, words)))
        .kids(pinned)
        .kid_if(!page.recent.is_empty(), || {
            block().kid(h3(p, "Recent folders")).kids(recent)
        })
        .kid(new);
    Dialog {
        title: format!("Folders on {}", page.computer),
        width: 478.,
        body: rows,
        footer: vec![btn(p, Look::Primary, "Done").on(FoldersAction::Close)],
        close: FoldersAction::Close,
    }
}

/// Shows the dialog and returns what someone did in it.
pub fn show(ctx: &Context, page: &mut Folders) -> Vec<FoldersAction> {
    let form = Fields::new(ctx);
    let entered = form.entered(ctx, path());
    let mut seen = crate::view::dialog(ctx, id(), form.narrow, dialog(form, page));
    for (index, one) in page.pinned.iter().enumerate() {
        let answer = seen.answer(format!("account-{index}"));
        if let Some(Took::One(at)) = one.accounts.pick(answer) {
            seen.actions.push(FoldersAction::Account(index, at));
        }
    }
    if let Some(Took::One(at)) = page.accounts.pick(seen.answer("account")) {
        seen.actions.push(FoldersAction::With(at));
    }
    if entered && page.ready {
        seen.actions.push(FoldersAction::Pin);
    }
    seen.actions
}
