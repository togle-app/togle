//! Looks for a folder on another computer, which lists its own.
use super::{folders::result, form::*};
use crate::{
    pages::route::warning,
    ui::Symbol,
    view::{Look, *},
};
use egui::{Context, Id};

pub struct Browse {
    pub computer: String,
    /// The folder whose content is listed.
    pub path: String,
    pub names: Vec<String>,
    /// There is a folder around it.
    pub up: bool,
    /// There are more than these.
    pub more: bool,
    /// The name of a folder to make.
    pub name: Option<String>,
    /// The computer has not answered yet.
    pub waits: bool,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BrowseAction {
    Up,
    Open(usize),
    More,
    /// Asks for the name of a new folder.
    New,
    Make,
    Take,
    Close,
}

pub fn id() -> Id {
    Id::new("browse-folders")
}

/// Where the name of a new folder is written.
pub fn name() -> Id {
    id().with("name")
}

pub fn dialog(form: Fields, page: &mut Browse) -> Dialog<'_, BrowseAction> {
    let p = form.p;
    let names = page.names.iter().enumerate().map(|(index, name)| {
        result(form, Symbol::Folder, name)
            .mb(8.)
            .kid(icon(Symbol::Right, 15.).ink(p.muted))
            .disabled(page.waits)
            .on(BrowseAction::Open(index))
    });
    let none = page.names.is_empty() && !page.waits && page.problem.is_none();
    let list = block()
        .kid_if(page.up, || {
            result(form, Symbol::Back, "Up one folder")
                .mb(8.)
                .disabled(page.waits)
                .on(BrowseAction::Up)
        })
        .kids(names)
        .kid_if(none, || small(p, "No folders in it."))
        .kid_if(page.waits && page.names.is_empty(), || {
            small(p, "Reading the folders…")
        })
        .kid_if(page.more, || {
            btn(p, Look::Plain, "Show more")
                .disabled(page.waits)
                .on(BrowseAction::More)
        });
    let making = page.name.is_some();
    let empty = page
        .name
        .as_ref()
        .is_some_and(|name| name.trim().is_empty());
    let mut rows = form.rows().kid(
        row()
            .kids([
                icon(Symbol::Folder, 17.),
                strong(p, &page.path)
                    .px(13.)
                    .ellipsis()
                    .grow()
                    .tip(&page.path),
            ])
            .kid_if(!making, || {
                btn_with(p, Look::Plain, Symbol::Plus, "New folder…").on(BrowseAction::New)
            }),
    );
    if let Some(value) = &mut page.name {
        let input = form.input(name(), "Name of the new folder", value, "New folder");
        rows = rows.kid(
            row().kid(input.grow()).kid(
                btn(p, Look::Soft, "Create")
                    .disabled(empty || page.waits)
                    .on(BrowseAction::Make),
            ),
        );
    }
    rows = rows
        .maybe(page.problem.as_ref().map(|words| warning(p, words).m(0.)))
        .kid(list);
    Dialog {
        title: format!("Choose a folder on {}", page.computer),
        width: 478.,
        body: rows,
        footer: answers(
            p,
            &BrowseAction::Close,
            "Use this folder",
            !page.waits && !page.path.is_empty(),
            BrowseAction::Take,
        ),
        close: BrowseAction::Close,
    }
}

/// Shows the dialog and returns what someone did in it.
pub fn show(ctx: &Context, page: &mut Browse) -> Vec<BrowseAction> {
    let form = Fields::new(ctx);
    let entered = form.entered(ctx, name());
    let ready = page
        .name
        .as_ref()
        .is_some_and(|name| !name.trim().is_empty());
    let mut seen = crate::view::dialog(ctx, id(), form.narrow, dialog(form, page));
    if entered && ready && !page.waits {
        seen.actions.push(BrowseAction::Make);
    }
    seen.actions
}
